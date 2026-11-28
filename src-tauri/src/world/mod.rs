use crate::error::AppResult;
use crate::persistence::{ChunkRow, Database, ObjectRow};
use crate::semantic::SemanticService;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const CHUNK_SIZE: f64 = 20.0;
pub const GENERATION_RADIUS: f64 = 40.0;
pub const VISIBILITY_RADIUS: f64 = 20.0;
pub const COLLECTION_RADIUS: f64 = 1.2;
pub const TEXT_REWARD: i64 = 10;
pub const COMMIT_REWARD: i64 = 100;
pub const PLAYER_SPEED: f64 = 3.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldObjectDto {
    pub id: String,
    #[serde(rename = "type")]
    pub object_type: String,
    pub text: String,
    pub position: [f64; 3],
    pub points: i64,
    pub related_to: Vec<String>,
    pub collected: bool,
    pub icon: Option<String>,
    pub command: Option<String>,
    pub status: Option<String>,
}

impl From<&ObjectRow> for WorldObjectDto {
    fn from(obj: &ObjectRow) -> Self {
        let related: Vec<String> =
            serde_json::from_str(&obj.related_to).unwrap_or_default();
        Self {
            id: obj.id.clone(),
            object_type: obj.object_type.clone(),
            text: obj.text.clone(),
            position: [obj.position_x, obj.position_y, obj.position_z],
            points: obj.points,
            related_to: related,
            collected: obj.collected,
            icon: obj.icon.clone(),
            command: obj.command.clone(),
            status: obj.status.clone(),
        }
    }
}

pub fn chunk_coords(x: f64, z: f64) -> (i32, i32) {
    (
        (x / CHUNK_SIZE).floor() as i32,
        (z / CHUNK_SIZE).floor() as i32,
    )
}

fn stable_id(walk_id: &str, parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(walk_id.as_bytes());
    for p in parts {
        hasher.update(p.as_bytes());
        hasher.update(b"|");
    }
    let digest = hasher.finalize();
    hex::encode(&digest[..16])
}

fn stable_f64(seed: &str, salt: &str) -> f64 {
    let mut hasher = Sha256::new();
    hasher.update(seed.as_bytes());
    hasher.update(salt.as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    (u64::from_le_bytes(bytes) as f64) / (u64::MAX as f64)
}

pub fn ensure_chunks_around(
    db: &Database,
    semantic: &SemanticService,
    walk_id: &str,
    seed: &str,
    x: f64,
    z: f64,
    include_commit_action: bool,
) -> AppResult<Vec<WorldObjectDto>> {
    let (cx, cz) = chunk_coords(x, z);
    let span = ((GENERATION_RADIUS / CHUNK_SIZE).ceil() as i32).max(1);
    for dx in -span..=span {
        for dz in -span..=span {
            let chunk_x = cx + dx;
            let chunk_z = cz + dz;
            let center_x = (chunk_x as f64 + 0.5) * CHUNK_SIZE;
            let center_z = (chunk_z as f64 + 0.5) * CHUNK_SIZE;
            let dist = ((center_x - x).powi(2) + (center_z - z).powi(2)).sqrt();
            if dist > GENERATION_RADIUS + CHUNK_SIZE {
                continue;
            }
            generate_chunk_if_needed(
                db,
                semantic,
                walk_id,
                seed,
                chunk_x,
                chunk_z,
                include_commit_action && chunk_x == 0 && chunk_z == 0,
            )?;
        }
    }

    let objects = db.objects_near(walk_id, x, z, VISIBILITY_RADIUS + 5.0)?;
    Ok(objects
        .iter()
        .filter(|o| !o.collected || o.object_type == "action")
        .filter(|o| {
            if o.object_type == "action" && o.status.as_deref() == Some("completed") {
                return false;
            }
            true
        })
        .map(WorldObjectDto::from)
        .collect())
}

fn generate_chunk_if_needed(
    db: &Database,
    semantic: &SemanticService,
    walk_id: &str,
    seed: &str,
    chunk_x: i32,
    chunk_z: i32,
    place_commit: bool,
) -> AppResult<()> {
    if db.get_chunk(walk_id, chunk_x, chunk_z)?.is_some() {
        return Ok(());
    }

    let now = Utc::now().to_rfc3339();
    let chunk_id = stable_id(walk_id, &[&format!("chunk:{chunk_x}:{chunk_z}")]);
    db.upsert_chunk(&ChunkRow {
        id: chunk_id.clone(),
        walk_id: walk_id.to_string(),
        chunk_x,
        chunk_z,
        generated_at: now.clone(),
    })?;

    // Context from nearby existing objects
    let center_x = (chunk_x as f64 + 0.5) * CHUNK_SIZE;
    let center_z = (chunk_z as f64 + 0.5) * CHUNK_SIZE;
    let nearby = db.objects_near(walk_id, center_x, center_z, GENERATION_RADIUS)?;
    let context: Vec<String> = nearby
        .iter()
        .filter(|o| o.object_type != "action")
        .map(|o| o.text.clone())
        .take(16)
        .collect();
    let openai_key = db
        .get_setting(crate::persistence::Database::SETTING_OPENAI_API_KEY)?
        .filter(|k| !k.trim().is_empty());
    let (generated, _provider) =
        semantic.generate(seed, &context, 12, openai_key.as_deref());

    let mut occupied: Vec<(f64, f64)> = nearby
        .iter()
        .map(|o| (o.position_x, o.position_z))
        .collect();
    let existing_texts: std::collections::HashSet<String> = nearby
        .iter()
        .map(|o| o.text.to_lowercase())
        .collect();

    for (i, item) in generated.into_iter().enumerate() {
        if existing_texts.contains(&item.text.to_lowercase()) {
            continue;
        }
        let mut placed = None;
        for attempt in 0..16 {
            let px = (chunk_x as f64) * CHUNK_SIZE
                + 1.5
                + stable_f64(seed, &format!("{chunk_x}-{chunk_z}-{i}-{attempt}-x"))
                    * (CHUNK_SIZE - 3.0);
            let pz = (chunk_z as f64) * CHUNK_SIZE
                + 1.5
                + stable_f64(seed, &format!("{chunk_x}-{chunk_z}-{i}-{attempt}-z"))
                    * (CHUNK_SIZE - 3.0);
            let ok = occupied.iter().all(|(ox, oz)| {
                let dx = ox - px;
                let dz = oz - pz;
                (dx * dx + dz * dz).sqrt() >= 1.8
            });
            if ok {
                placed = Some((px, pz));
                break;
            }
        }
        let Some((px, pz)) = placed else {
            continue;
        };
        occupied.push((px, pz));
        let obj_id = stable_id(
            walk_id,
            &[&format!("obj:{chunk_x}:{chunk_z}:{}:{}", item.text, i)],
        );
        db.insert_object(&ObjectRow {
            id: obj_id,
            walk_id: walk_id.to_string(),
            chunk_id: chunk_id.clone(),
            object_type: item.kind,
            text: item.text,
            points: TEXT_REWARD,
            position_x: px,
            position_y: 0.0,
            position_z: pz,
            related_to: serde_json::to_string(&item.related_to)?,
            icon: None,
            command: None,
            status: None,
            collected: false,
        })?;
    }

    if place_commit {
        let action_id = stable_id(walk_id, &["action:commit:home"]);
        db.insert_object(&ObjectRow {
            id: action_id,
            walk_id: walk_id.to_string(),
            chunk_id,
            object_type: "action".into(),
            text: "Commit".into(),
            points: COMMIT_REWARD,
            position_x: 8.0,
            position_y: 0.0,
            position_z: 0.0,
            related_to: "[]".into(),
            icon: Some("commit".into()),
            command: Some("commit".into()),
            status: Some("available".into()),
            collected: false,
        })?;
    }

    Ok(())
}

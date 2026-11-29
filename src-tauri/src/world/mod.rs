use crate::error::AppResult;
use crate::persistence::{ChunkRow, Database, ObjectRow, ProposalMeta, WalkRow};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const CHUNK_SIZE: f64 = 20.0;
pub const GENERATION_RADIUS: f64 = 40.0;
pub const VISIBILITY_RADIUS: f64 = 20.0;
pub const INTERACTION_RADIUS: f64 = 1.6;
/// Points for each verified applied proposal.
pub const PROPOSAL_REWARD: i64 = 10;
pub const COMMIT_REWARD: i64 = 100;
pub const PLAYER_SPEED: f64 = 5.5;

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
    /// Preview metadata for code proposals (never the writable payload).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub likely_paths: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_lines: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_lines: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fail_reason: Option<String>,
}

impl WorldObjectDto {
    pub fn with_proposal(mut self, meta: &ProposalMeta) -> Self {
        self.proposal_id = Some(meta.proposal_id.clone());
        self.summary = Some(meta.summary.clone());
        self.path = Some(meta.path.clone());
        self.why = Some(meta.why.clone());
        self.effort = Some(meta.effort.clone());
        self.likely_paths = Some(meta.likely_paths.clone());
        self.added_lines = Some(meta.added_lines);
        self.removed_lines = Some(meta.removed_lines);
        self.fail_reason = meta.fail_reason.clone();
        self
    }
}

impl From<&ObjectRow> for WorldObjectDto {
    fn from(obj: &ObjectRow) -> Self {
        let related: Vec<String> = serde_json::from_str(&obj.related_to).unwrap_or_default();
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
            proposal_id: None,
            summary: None,
            path: None,
            why: None,
            effort: None,
            likely_paths: None,
            added_lines: None,
            removed_lines: None,
            fail_reason: None,
        }
    }
}

pub fn chunk_coords(x: f64, z: f64) -> (i32, i32) {
    (
        (x / CHUNK_SIZE).floor() as i32,
        (z / CHUNK_SIZE).floor() as i32,
    )
}

pub(crate) fn stable_id(walk_id: &str, parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(walk_id.as_bytes());
    for p in parts {
        hasher.update(p.as_bytes());
        hasher.update(b"|");
    }
    let digest = hasher.finalize();
    hex::encode(&digest[..16])
}

pub(crate) fn stable_f64(seed: &str, salt: &str) -> f64 {
    let mut hasher = Sha256::new();
    hasher.update(seed.as_bytes());
    hasher.update(salt.as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    (u64::from_le_bytes(bytes) as f64) / (u64::MAX as f64)
}

/// Spawn clearing: no proposal is placed within this radius of the avatar (clear center).
pub const SPAWN_CLEAR_RADIUS: f64 = 3.0;
/// Fog rim: new words appear in this band around the player (readable, approachable).
const RIM_MIN_RADIUS: f64 = 6.0;
const RIM_MAX_RADIUS: f64 = 12.0;
const PROPOSAL_MIN_GAP: f64 = 2.2;

/// Fog-rim placement with optional affinity toward a neighbor cluster. Deterministic for `(seed, key)`.
pub(crate) fn find_fog_rim_position(
    seed: &str,
    key: &str,
    cx: f64,
    cz: f64,
    occupied: &[(f64, f64)],
    affinity: Option<(f64, f64)>,
) -> Option<(f64, f64)> {
    let avoid = [(cx, cz, SPAWN_CLEAR_RADIUS)];
    let base_angle = affinity
        .map(|(ax, az)| (ax - cx).atan2(az - cz))
        .unwrap_or(0.0);
    for attempt in 0..48 {
        let jitter =
            (stable_f64(seed, &format!("{key}-{attempt}-a")) - 0.5) * std::f64::consts::TAU;
        let angle = if affinity.is_some() {
            // Stay near the neighbor cluster (±~50°) while still exploring the rim.
            base_angle + jitter * 0.28
        } else {
            std::f64::consts::TAU * stable_f64(seed, &format!("{key}-{attempt}-full"))
        };
        let radius = RIM_MIN_RADIUS
            + stable_f64(seed, &format!("{key}-{attempt}-r"))
                * (RIM_MAX_RADIUS - RIM_MIN_RADIUS).max(0.5);
        let px = cx + radius * angle.sin();
        let pz = cz + radius * angle.cos();
        let clear_of_zones = avoid
            .iter()
            .all(|(ax, az, r)| ((ax - px).powi(2) + (az - pz).powi(2)).sqrt() >= *r);
        let clear_of_objects = occupied
            .iter()
            .all(|(ox, oz)| ((ox - px).powi(2) + (oz - pz).powi(2)).sqrt() >= PROPOSAL_MIN_GAP);
        if clear_of_zones && clear_of_objects {
            return Some((px, pz));
        }
    }
    None
}

/// Ensure the world chunk row for a coordinate exists and return its id.
pub(crate) fn ensure_chunk_row(
    db: &Database,
    walk_id: &str,
    chunk_x: i32,
    chunk_z: i32,
) -> AppResult<String> {
    let chunk_id = stable_id(walk_id, &[&format!("chunk:{chunk_x}:{chunk_z}")]);
    if db.get_chunk(walk_id, chunk_x, chunk_z)?.is_none() {
        db.upsert_chunk(&ChunkRow {
            id: chunk_id.clone(),
            walk_id: walk_id.to_string(),
            chunk_x,
            chunk_z,
            generated_at: Utc::now().to_rfc3339(),
        })?;
    }
    Ok(chunk_id)
}

/// Build (not insert) the world object for a proposal on the fog rim around `(cx, cz)`.
/// Optional `affinity` pulls placement toward a nearby cluster. Persisting is done atomically
/// with the proposal by `Database::insert_ready_proposal`.
pub(crate) fn place_proposal_object_affinity(
    db: &Database,
    walk: &WalkRow,
    proposal_id: &str,
    title: &str,
    cx: f64,
    cz: f64,
    occupied: &[(f64, f64)],
    affinity: Option<(f64, f64)>,
) -> AppResult<Option<ObjectRow>> {
    let Some((px, pz)) = find_fog_rim_position(
        &walk.seed,
        &format!("proposal:{proposal_id}"),
        cx,
        cz,
        occupied,
        affinity,
    ) else {
        return Ok(None);
    };
    let (chunk_x, chunk_z) = chunk_coords(px, pz);
    let chunk_id = ensure_chunk_row(db, &walk.id, chunk_x, chunk_z)?;
    Ok(Some(ObjectRow {
        id: stable_id(&walk.id, &[&format!("obj:proposal:{proposal_id}")]),
        walk_id: walk.id.clone(),
        chunk_id,
        object_type: "proposal".into(),
        text: title.to_string(),
        points: PROPOSAL_REWARD,
        position_x: px,
        position_y: 0.0,
        position_z: pz,
        related_to: "[]".into(),
        icon: Some("code".into()),
        command: None,
        status: Some("ready".into()),
        collected: false,
    }))
}

/// The walk's world around `(x, z)`: persisted ready proposals (no Commit portal — council
/// decides commits). No text generation and no network/provider calls here.
pub fn ensure_for_walk(
    db: &Database,
    walk: &WalkRow,
    x: f64,
    z: f64,
) -> AppResult<Vec<WorldObjectDto>> {
    let meta = db.proposal_meta_for_walk(&walk.id)?;
    let objects = db.objects_near(&walk.id, x, z, VISIBILITY_RADIUS + 5.0)?;
    Ok(objects
        .iter()
        .filter_map(|o| match o.object_type.as_str() {
            "proposal" if !o.collected => meta
                .get(&o.id)
                .map(|m| WorldObjectDto::from(o).with_proposal(m)),
            _ => None,
        })
        .collect())
}

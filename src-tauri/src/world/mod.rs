use crate::error::AppResult;
use crate::persistence::{ChunkRow, Database, ObjectRow, ProposalMeta, WalkRow};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const CHUNK_SIZE: f64 = 20.0;
pub const GENERATION_RADIUS: f64 = 40.0;
pub const PROPOSAL_REFILL_RADIUS: f64 = 10.0;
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

const RIM_MIN_RADIUS: f64 = 5.8;
const RIM_MAX_RADIUS: f64 = 9.2;
// The map is wider than it is tall, and proposal labels need more room side by side.
const RIM_ASPECT: f64 = 0.73;
const PROPOSAL_GAP_X: f64 = 4.3;
const PROPOSAL_GAP_Z: f64 = 2.1;

/// Fill gaps around the player, using thematic affinity as a small preference.
pub(crate) fn find_fog_rim_position(
    seed: &str,
    key: &str,
    cx: f64,
    cz: f64,
    occupied: &[(f64, f64)],
    affinity: Option<(f64, f64)>,
) -> Option<(f64, f64)> {
    let nearby_angles: Vec<f64> = occupied
        .iter()
        .filter_map(|&(x, z)| {
            let dx = x - cx;
            let dz = z - cz;
            let distance = dx.hypot(dz);
            (distance > 0.0 && distance <= PROPOSAL_REFILL_RADIUS)
                .then(|| (dz / RIM_ASPECT).atan2(dx))
        })
        .collect();
    let affinity_angle = affinity
        .filter(|&(x, z)| (x - cx).hypot(z - cz) <= PROPOSAL_REFILL_RADIUS)
        .map(|(x, z)| ((z - cz) / RIM_ASPECT).atan2(x - cx));

    const CANDIDATES: usize = 48;
    let start = stable_f64(seed, &format!("{key}-angle"));
    let mut best = None;
    let mut best_score = f64::NEG_INFINITY;
    for attempt in 0..CANDIDATES {
        let angle = std::f64::consts::TAU * (start + attempt as f64 / CANDIDATES as f64);
        let radius = RIM_MIN_RADIUS
            + stable_f64(seed, &format!("{key}-{attempt}-r")) * (RIM_MAX_RADIUS - RIM_MIN_RADIUS);
        let (sin, cos) = angle.sin_cos();
        let px = cx + radius * cos;
        let pz = cz + radius * sin * RIM_ASPECT;
        let nearest = occupied
            .iter()
            .map(|(x, z)| ((x - px) / PROPOSAL_GAP_X).hypot((z - pz) / PROPOSAL_GAP_Z))
            .fold(f64::INFINITY, f64::min);
        if nearest < 0.78 {
            continue;
        }
        let crowding = nearby_angles
            .iter()
            .map(|occupied_angle| (angle - occupied_angle).cos())
            .fold(-1.0, f64::max);
        let affinity_score = affinity_angle.map_or(0.0, |a| 0.12 * (angle - a).cos());
        // Prefer full label spacing, while allowing tighter gaps in a nearly full ring.
        let overlap_penalty = 5.0 * (1.0 - nearest).max(0.0);
        let score = -crowding + 0.22 * nearest.min(2.0) + affinity_score - overlap_penalty;
        if score > best_score {
            best = Some((px, pz));
            best_score = score;
        }
    }
    best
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
    let objects = db.objects_near(&walk.id, x, z, VISIBILITY_RADIUS + 5.0, true)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proposals_fill_all_directions_even_with_affinity() {
        let (cx, cz) = (25.0, -16.0);
        for i in 0..40 {
            let seed = format!("seed-{i}");
            let mut occupied = Vec::new();
            for j in 0..10 {
                let key = format!("proposal:{j}");
                let (x, z) =
                    find_fog_rim_position(&seed, &key, cx, cz, &occupied, Some((cx + 6.0, cz)))
                        .expect("the ring should have room for a full local buffer");
                assert!((x - cx).hypot(z - cz) <= PROPOSAL_REFILL_RADIUS);
                occupied.push((x, z));
            }
            for (right, below) in [(true, true), (true, false), (false, true), (false, false)] {
                assert!(occupied
                    .iter()
                    .any(|&(x, z)| (x > cx) == right && (z > cz) == below));
            }
        }
    }
}

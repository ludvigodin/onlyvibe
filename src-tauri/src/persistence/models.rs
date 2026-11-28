use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryRow {
    pub id: String,
    pub path: String,
    pub branch: String,
    pub authorized_commits: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WalkRow {
    pub id: String,
    pub repository_id: String,
    pub seed: String,
    pub score: i64,
    pub distance: f64,
    pub position_x: f64,
    pub position_y: f64,
    pub position_z: f64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkRow {
    pub id: String,
    pub walk_id: String,
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub generated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectRow {
    pub id: String,
    pub walk_id: String,
    pub chunk_id: String,
    pub object_type: String,
    pub text: String,
    pub points: i64,
    pub position_x: f64,
    pub position_y: f64,
    pub position_z: f64,
    pub related_to: String,
    pub icon: Option<String>,
    pub command: Option<String>,
    pub status: Option<String>,
    pub collected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRow {
    pub id: String,
    pub walk_id: String,
    pub object_id: String,
    pub text: String,
    pub points: i64,
    pub committed: bool,
    pub batch_id: Option<String>,
    pub collected_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionExecutionRow {
    pub id: String,
    pub walk_id: String,
    pub action_id: String,
    pub batch_id: String,
    pub status: String,
    pub error_message: Option<String>,
    pub commit_hash: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

use bcore_core::ChunkPos;

use super::graph::{ChunkPyramid, ChunkStatus};
use crate::WorldgenVersion;

/// `Partial` has available data with known omissions, never a native completed
/// status. Saved admission does not count as a generation attempt.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StageState {
    #[default]
    Pending,
    Running,
    Complete,
    Partial,
    Failed,
}

impl StageState {
    pub(crate) fn has_data(self) -> bool {
        matches!(self, Self::Complete | Self::Partial)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StageProgress {
    pub state: StageState,
    pub attempts: u32,
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkProgress {
    pub pos: ChunkPos,
    version: WorldgenVersion,
    /// Native order for this world, including pending stages.
    pub stages: Box<[StageProgress]>,
}

impl ChunkProgress {
    pub(super) fn new(pos: ChunkPos, version: WorldgenVersion) -> Self {
        Self {
            pos,
            version,
            stages: vec![StageProgress::default(); version.statuses().len()].into_boxed_slice(),
        }
    }

    pub fn statuses(&self) -> &'static [ChunkStatus] {
        self.version.statuses()
    }

    pub fn try_stage(&self, status: ChunkStatus) -> Option<&StageProgress> {
        self.stages.get(status.index_in(self.version)?)
    }

    /// The status must belong to this world. Use `try_stage` for version-specific queries.
    pub fn stage(&self, status: ChunkStatus) -> &StageProgress {
        self.try_stage(status).expect("status in this world")
    }

    pub(super) fn stage_mut(&mut self, status: ChunkStatus) -> &mut StageProgress {
        &mut self.stages[status.index_in(self.version).expect("status in this world")]
    }

    /// Highest contiguous stage with complete implementation coverage.
    pub fn completed_status(&self) -> Option<ChunkStatus> {
        self.contiguous_status(|state| state == StageState::Complete)
    }

    pub(crate) fn available_status(&self) -> Option<ChunkStatus> {
        self.contiguous_status(StageState::has_data)
    }

    fn contiguous_status(&self, ready: impl Fn(StageState) -> bool) -> Option<ChunkStatus> {
        self.statuses()
            .iter()
            .zip(self.stages.iter())
            .take_while(|(_, stage)| ready(stage.state))
            .map(|(&status, _)| status)
            .last()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureWork {
    pub step: usize,
    pub index: usize,
    pub feature: String,
    pub placed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingFeature {
    pub source: ChunkPos,
    pub step: usize,
    pub index: usize,
    pub feature: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFeatureCoverage {
    pub source: ChunkPos,
    /// Monotonic within this world; records actual execution, not a global sort.
    pub sequence: u64,
    pub mineshafts_processed: bool,
    pub completed: Vec<FeatureWork>,
    pub missing: Vec<MissingFeature>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MissingStage {
    pub status: ChunkStatus,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerCoverage {
    pub status: ChunkStatus,
    pub radius: usize,
    pub required_chunks: usize,
    pub complete: usize,
    pub partial: usize,
    pub pending: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationCoverage {
    pub requested_status: ChunkStatus,
    /// Dependency table for this observation. Imported BCC data has zero generation attempts.
    pub pyramid: ChunkPyramid,
    pub target: ChunkProgress,
    pub layers: Vec<LayerCoverage>,
    pub feature_sources: Vec<SourceFeatureCoverage>,
    pub missing_stages: Vec<MissingStage>,
    /// All potential direct incoming writers have finished their supported work.
    /// This is not FULL, lighting, or postProcessGeneration completion.
    pub incoming_sources_finished: bool,
}

impl GenerationCoverage {
    pub fn missing_features(&self) -> impl Iterator<Item = &MissingFeature> {
        self.feature_sources
            .iter()
            .flat_map(|source| &source.missing)
    }

    pub fn is_complete(&self) -> bool {
        self.missing_stages.is_empty()
            && self.missing_features().next().is_none()
            && self
                .layers
                .iter()
                .all(|layer| layer.complete == layer.required_chunks)
    }
}

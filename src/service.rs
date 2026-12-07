//! Shared application boundary for CLI requests and MCP tools.
use crate::{Error, Result, inspect, jobs, media, store::Store, workflow};
use agentcut_core::OperationBatch;
use agentcut_render::FfmpegBackend;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

const EDITS: &[&str] = &[
    "project.rename",
    "sequence.add",
    "sequence.set",
    "track.add",
    "track.set",
    "clip.add",
    "item.set",
    "item.move",
    "item.remove",
    "text.add",
    "caption.add",
    "item.trim",
    "item.split",
    "item.duplicate",
    "track.reorder",
    "track.remove",
    "effect.add",
    "effect.set",
    "effect.remove",
    "keyframe.set",
    "keyframe.remove",
    "bus.add",
    "bus.set",
    "bus.remove",
    "transition.add",
    "transition.remove",
    "marker.add",
    "marker.remove",
];
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "command",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Request {
    Doctor {},
    HostReadiness {
        workspace: PathBuf,
    },
    Capabilities {},
    Schema {},
    AgentGuide {},
    Create {
        project: PathBuf,
        name: String,
    },
    Status {
        project: PathBuf,
    },
    Resume {
        project: PathBuf,
    },
    History {
        project: PathBuf,
        #[serde(default)]
        after: u64,
        #[serde(default)]
        through: Option<u64>,
        #[serde(default = "limit")]
        limit: u32,
    },
    Diff {
        project: PathBuf,
        from: u64,
        to: u64,
    },
    RequestOutcome {
        project: PathBuf,
        key: String,
    },
    Import {
        project: PathBuf,
        source: PathBuf,
        id: String,
        expected_revision: u64,
        key: String,
    },
    Apply {
        project: PathBuf,
        batch: Value,
        #[serde(default)]
        dry_run: bool,
    },
    Restore {
        project: PathBuf,
        revision: u64,
        expected_revision: u64,
        key: String,
    },
    Unprotect {
        project: PathBuf,
        id: String,
        expected_revision: u64,
        key: String,
    },
    Protect {
        project: PathBuf,
        range: Value,
        expected_revision: u64,
        key: String,
    },
    Assemble {
        project: PathBuf,
        edit: crate::assembly::Assemble,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        dry_run: bool,
    },
    PlanEdit {
        project: PathBuf,
        plan: crate::editorial::EditPlan,
        expected_revision: u64,
    },
    ApplyEditPlan {
        project: PathBuf,
        plan: crate::editorial::EditPlan,
        expected_revision: u64,
        key: String,
        plan_sha256: String,
        #[serde(default)]
        dry_run: bool,
    },
    EditPreflight {
        project: PathBuf,
        #[serde(default = "sequence")]
        sequence: String,
    },
    CompareOutputs {
        project: PathBuf,
        baseline_job: String,
        candidate_job: String,
    },
    QuoteSelects {
        project: PathBuf,
        expected_revision: u64,
        request: crate::discovery::QuoteSelects,
    },
    ScreenText {
        project: PathBuf,
        asset_id: String,
        start_ms: i64,
        end_ms: i64,
        #[serde(default = "default_sample_ms")]
        sample_every_ms: u32,
        #[serde(default = "crate::source_views::screen_text::english")]
        language: String,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        no_launch: bool,
    },
    ScreenSearch {
        project: PathBuf,
        query: String,
        #[serde(default)]
        job_ids: Vec<String>,
        #[serde(default = "limit")]
        limit: u32,
    },
    ContentQc {
        project: PathBuf,
        id: String,
        #[serde(default = "crate::content_qc::default_min_ms")]
        min_duration_ms: u32,
    },
    PreviewRange {
        project: PathBuf,
        sequence: String,
        destination: PathBuf,
        expected_revision: u64,
        start_frame: i64,
        end_frame: i64,
    },
    SourceEvidence {
        project: PathBuf,
        expected_revision: u64,
        query: crate::discovery::EvidenceQuery,
    },
    PrepareHighlights {
        project: PathBuf,
        expected_revision: u64,
        brief: crate::discovery::HighlightBrief,
    },
    ProviderSearch {
        project: PathBuf,
        expected_revision: u64,
        search: crate::discovery::ProviderSearch,
    },
    ProviderSearchResults {
        project: PathBuf,
        expected_revision: u64,
        job_id: String,
        output_prefix: String,
    },
    SuggestReframe {
        project: PathBuf,
        expected_revision: u64,
        observations: crate::smart_reframe::ReframeRequest,
    },
    AudioCleanup {
        project: PathBuf,
        expected_revision: u64,
        key: String,
        edit: crate::audio_cleanup::CleanupEdit,
        #[serde(default)]
        dry_run: bool,
    },
    ReviewImport {
        project: PathBuf,
        expected_revision: u64,
        key: String,
        draft: crate::review_import::ReviewDraft,
        #[serde(default)]
        dry_run: bool,
    },
    PreviewWordAlignment {
        project: PathBuf,
        expected_revision: u64,
        proposal: crate::word_alignment::AlignmentProposal,
    },
    AcceptWordAlignment {
        project: PathBuf,
        expected_revision: u64,
        key: String,
        proposal: crate::word_alignment::AlignmentProposal,
        review: crate::word_alignment::AlignmentReview,
        #[serde(default)]
        dry_run: bool,
    },
    WordAlignment {
        project: PathBuf,
        asset_id: String,
        #[serde(default)]
        expected_revision: Option<u64>,
        #[serde(default)]
        offset: u32,
        #[serde(default = "limit")]
        limit: u32,
    },
    TranslationContext {
        project: PathBuf,
        sequence: String,
        expected_revision: u64,
        #[serde(default)]
        offset: u32,
        #[serde(default = "limit")]
        limit: u32,
    },
    PlanTranslation {
        project: PathBuf,
        expected_revision: u64,
        key: String,
        proposal: crate::translation::TranslationProposal,
    },
    BatchDeliveryCheck {
        project: PathBuf,
        id: String,
        brief: crate::delivery_batch::BatchBrief,
    },
    BatchDelivery {
        project: PathBuf,
        id: String,
        destination: PathBuf,
        brief: crate::delivery_batch::BatchBrief,
    },
    ThumbnailCandidates {
        project: PathBuf,
        id: String,
        destination: PathBuf,
        selection: crate::thumbnails::ThumbnailRequest,
    },
    AgentMedia {
        media: crate::mcp::MediaRequest,
    },
    ChapterDraft {
        project: PathBuf,
        id: String,
        selections: Vec<crate::chapters::ChapterSelection>,
    },
    DeliveryCheck {
        project: PathBuf,
        id: String,
        brief: crate::delivery_check::DeliveryBrief,
    },
    /// Check planned properties at the current revision before encoding.
    DeliveryPreflight {
        project: PathBuf,
        sequence: String,
        expected_revision: u64,
        brief: crate::delivery_check::DeliveryBrief,
    },
    Compose {
        project: PathBuf,
        edit: workflow::Compose,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        dry_run: bool,
    },
    TranscribeStart {
        project: PathBuf,
        asset_id: String,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        no_launch: bool,
    },
    /// Import UTF-8 SubRip or WebVTT source captions into transcript history.
    SubtitleImport {
        project: PathBuf,
        asset_id: String,
        language: String,
        document: String,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        dry_run: bool,
    },
    TranscriptImport {
        project: PathBuf,
        transcript: workflow::Transcript,
        expected_revision: u64,
        key: String,
    },
    TranscriptSearch {
        project: PathBuf,
        query: String,
        #[serde(default)]
        asset_id: Option<String>,
        #[serde(default)]
        across_cues: bool,
        #[serde(default)]
        canonical_unicode: bool,
        #[serde(default)]
        join_without_spaces: bool,
        #[serde(default)]
        max_gap_ms: Option<u32>,
        #[serde(default)]
        expected_revision: Option<u64>,
        #[serde(default)]
        offset: u32,
        #[serde(default = "limit")]
        limit: u32,
    },
    Inspect {
        project: PathBuf,
        asset_id: String,
        #[serde(default)]
        kind: inspect::Kind,
        #[serde(default)]
        start_ms: i64,
        #[serde(default)]
        end_ms: Option<i64>,
    },
    Render {
        project: PathBuf,
        #[serde(default = "sequence")]
        sequence: String,
    },
    RenderStart {
        project: PathBuf,
        #[serde(default = "sequence")]
        sequence: String,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        no_launch: bool,
        #[serde(default)]
        priority: i32,
    },
    Imports {
        project: PathBuf,
    },
    Jobs {
        project: PathBuf,
    },
    JobStatus {
        project: PathBuf,
        id: String,
        /// Wait for active work for up to this many milliseconds. Zero reads once.
        #[serde(default)]
        #[schemars(range(max = jobs::MAX_WAIT_MS))]
        wait_ms: u32,
    },
    JobCancel {
        project: PathBuf,
        id: String,
    },
    JobRetry {
        project: PathBuf,
        id: String,
        #[serde(default)]
        no_launch: bool,
    },
    Artifacts {
        project: PathBuf,
    },
    Artifact {
        project: PathBuf,
        id: String,
        #[serde(default)]
        sheet: bool,
        #[serde(default)]
        preview: bool,
    },
    Backup {
        project: PathBuf,
        destination: PathBuf,
    },
    SourceStoryboard {
        project: PathBuf,
        request: crate::source_views::Storyboard,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        no_launch: bool,
        #[serde(default)]
        priority: i32,
    },
    BudgetPreview {
        project: PathBuf,
        request: crate::source_views::BudgetPreview,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        no_launch: bool,
        #[serde(default)]
        priority: i32,
    },
    AnalyzeStart {
        project: PathBuf,
        task: crate::analysis::Task,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        no_launch: bool,
        #[serde(default)]
        priority: i32,
    },
    LibraryExport {
        project: PathBuf,
        destination: PathBuf,
    },
    LibraryImport {
        project: PathBuf,
        source: PathBuf,
        prefix: String,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        dry_run: bool,
    },
    ImportUrl {
        project: PathBuf,
        url: String,
        id: String,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        sha256: Option<String>,
        #[serde(default = "download_bytes")]
        max_bytes: u64,
    },
    InterchangeExport {
        project: PathBuf,
        sequence: String,
    },
    InterchangeImport {
        project: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format_from_sequence: Option<String>,
        document: Value,
        id: String,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        dry_run: bool,
    },
    Catalog {
        workspace: PathBuf,
        #[serde(default)]
        query: String,
        #[serde(default)]
        offset: u32,
        #[serde(default = "limit")]
        limit: u32,
    },
    Maintain {
        workspace: PathBuf,
        #[serde(default = "grace")]
        grace_seconds: u64,
        #[serde(default = "yes")]
        dry_run: bool,
    },
    VerifyProject {
        project: PathBuf,
    },
    Relink {
        project: PathBuf,
        source: PathBuf,
        sha256: String,
    },
    CacheGc {
        project: PathBuf,
        #[serde(default = "grace")]
        grace_seconds: u64,
        #[serde(default = "yes")]
        dry_run: bool,
    },
    BackupRestore {
        source: PathBuf,
        destination: PathBuf,
    },
    BatchStart {
        project: PathBuf,
        sequences: Vec<String>,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        no_launch: bool,
        #[serde(default)]
        priority: i32,
    },
    BatchStatus {
        project: PathBuf,
        id: String,
        /// Wait for all children to finish. Zero reads once.
        #[serde(default)]
        #[schemars(range(max = jobs::MAX_WAIT_MS))]
        wait_ms: u32,
    },
    Delivery {
        project: PathBuf,
        id: String,
        destination: PathBuf,
    },
    Studio {
        project: PathBuf,
        edit: crate::studio::Edit,
        expected_revision: u64,
        key: String,
        #[serde(default)]
        dry_run: bool,
    },
    StudioState {
        project: PathBuf,
        #[serde(default = "decision_prefix")]
        prefix: String,
        #[serde(default)]
        offset: u32,
        #[serde(default = "limit")]
        limit: u32,
    },
    Reviews {
        project: PathBuf,
        sequence: String,
    },
    Describe {
        capability: String,
    },
}
fn decision_prefix() -> String {
    "avw.".into()
}
fn download_bytes() -> u64 {
    8 * 1024 * 1024 * 1024
}
fn yes() -> bool {
    true
}
fn grace() -> u64 {
    86400
}
fn sequence() -> String {
    "seq_main".into()
}
fn default_sample_ms() -> u32 {
    2000
}
fn limit() -> u32 {
    50
}

fn validate_job_wait(wait_ms: u32) -> Result<()> {
    if wait_ms > jobs::MAX_WAIT_MS {
        return Err(Error::Invalid(format!(
            "waitMs must be between 0 and {}",
            jobs::MAX_WAIT_MS
        )));
    }
    Ok(())
}
pub struct Service {
    pub root: Option<PathBuf>,
    pub backend: FfmpegBackend,
    pub executable: PathBuf,
    pub asr: Option<crate::asr::Config>,
    pub downloads: crate::transfer::Policy,
    pub provider: Option<crate::analysis::Provider>,
}
impl Service {
    pub(crate) fn path(&self, path: &Path) -> Result<PathBuf> {
        let raw = if let Some(root) = &self.root {
            if path.is_absolute() {
                path.to_path_buf()
            } else {
                root.join(path)
            }
        } else {
            path.to_path_buf()
        };
        let resolved = if raw.exists() {
            raw.canonicalize()?
        } else {
            let parent = raw
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            parent.canonicalize()?.join(
                raw.file_name()
                    .ok_or_else(|| Error::Invalid("path has no filename".into()))?,
            )
        };
        if let Some(root) = &self.root
            && !resolved.starts_with(root.canonicalize()?)
        {
            return Err(Error::Invalid(
                "path is outside the authorized workspace".into(),
            ));
        }
        Ok(resolved)
    }
    fn launch(&self, root: &Path) -> Result<()> {
        jobs::launch(root, &self.executable)
    }
    pub fn execute(&self, request: Request) -> Result<Value> {
        match request {
            Request::QuoteSelects {
                project,
                expected_revision,
                request,
            } => {
                let snapshot = Store::open_reader(&self.path(&project)?)?.project()?;
                crate::discovery::quote_selects(
                    &snapshot,
                    &project,
                    &self.backend,
                    expected_revision,
                    &request,
                )
            }
            Request::ScreenText {
                project,
                asset_id,
                start_ms,
                end_ms,
                sample_every_ms,
                language,
                expected_revision,
                key,
                no_launch,
            } => self.execute(Request::AnalyzeStart {
                project,
                expected_revision,
                key,
                no_launch,
                priority: 0,
                task: crate::analysis::Task::ScreenText(crate::source_views::screen_text::Index {
                    asset_id,
                    start_ms,
                    end_ms,
                    sample_every_ms,
                    language,
                }),
            }),
            Request::ScreenSearch {
                project,
                query,
                job_ids,
                limit,
            } => crate::source_views::screen_text::search(
                &self.path(&project)?,
                &project,
                &self.backend,
                &query,
                &job_ids,
                limit,
            ),
            Request::ContentQc {
                project,
                id,
                min_duration_ms,
            } => crate::content_qc::inspect(
                &self.path(&project)?,
                &project,
                &id,
                min_duration_ms,
                &self.backend,
            ),
            Request::PreviewRange {
                project,
                sequence,
                destination,
                expected_revision,
                start_frame,
                end_frame,
            } => crate::media::preview_range(
                &self.path(&project)?,
                &sequence,
                &self.path(&destination)?,
                expected_revision,
                start_frame,
                end_frame,
                &self.backend,
            ),
            Request::SourceStoryboard {
                project,
                request,
                expected_revision,
                key,
                no_launch,
                priority,
            } => self.execute(Request::AnalyzeStart {
                project,
                task: crate::analysis::Task::Storyboard(request),
                expected_revision,
                key,
                no_launch,
                priority,
            }),
            Request::BudgetPreview {
                project,
                request,
                expected_revision,
                key,
                no_launch,
                priority,
            } => self.execute(Request::AnalyzeStart {
                project,
                task: crate::analysis::Task::BudgetPreview(request),
                expected_revision,
                key,
                no_launch,
                priority,
            }),
            Request::AnalyzeStart {
                project,
                task,
                expected_revision,
                key,
                no_launch,
                priority,
            } => {
                let root = self.path(&project)?;
                let provider = if matches!(task, crate::analysis::Task::Provider { .. }) {
                    self.provider.clone()
                } else {
                    None
                };
                let input = jobs::RenderInput {
                    sequence: "seq_main".into(),
                    priority,
                    expected_revision,
                    ffmpeg: self.backend.ffmpeg_path().into(),
                    ffprobe: self.backend.ffprobe_path().into(),
                    asr: None,
                    analysis: Some(crate::analysis::Input { task, provider }),
                };
                let job = Store::open(&root)?.enqueue(&key, &input)?;
                if !no_launch && job.state == "queued" {
                    self.launch(&root)?;
                }
                Ok(serde_json::to_value(job)?)
            }
            Request::LibraryExport {
                project,
                destination,
            } => crate::library::export(&self.path(&project)?, &self.path(&destination)?),
            Request::LibraryImport {
                project,
                source,
                prefix,
                expected_revision,
                key,
                dry_run,
            } => Ok(serde_json::to_value(
                Store::open(&self.path(&project)?)?.library_import(
                    &self.path(&source)?,
                    &prefix,
                    expected_revision,
                    &key,
                    dry_run,
                )?,
            )?),
            Request::ImportUrl {
                project,
                url,
                id,
                expected_revision,
                key,
                sha256,
                max_bytes,
            } => crate::transfer::import(
                &self.path(&project)?,
                crate::transfer::Input {
                    url: &url,
                    id: &id,
                    expected: expected_revision,
                    key: &key,
                    sha256: sha256.as_deref(),
                    max_bytes,
                },
                &self.downloads,
                &self.backend,
            ),
            Request::InterchangeExport { project, sequence } => crate::interchange::export(
                &Store::open(&self.path(&project)?)?.project()?,
                &sequence,
            ),
            Request::InterchangeImport {
                project,
                format_from_sequence,
                document,
                id,
                expected_revision,
                key,
                dry_run,
            } => Ok(serde_json::to_value(
                Store::open(&self.path(&project)?)?.import_otio(
                    &document,
                    &id,
                    expected_revision,
                    &key,
                    dry_run,
                    format_from_sequence.as_deref(),
                )?,
            )?),
            Request::Catalog {
                workspace,
                query,
                offset,
                limit,
            } => crate::storage::catalog(&self.path(&workspace)?, &query, offset, limit),
            Request::VerifyProject { project } => crate::storage::verify(&self.path(&project)?),
            Request::Relink {
                project,
                source,
                sha256,
            } => crate::storage::relink(&self.path(&project)?, &self.path(&source)?, &sha256),
            Request::CacheGc {
                project,
                grace_seconds,
                dry_run,
            } => crate::storage::gc(&self.path(&project)?, grace_seconds, dry_run),
            Request::BackupRestore {
                source,
                destination,
            } => media::backup(&self.path(&source)?, &self.path(&destination)?),
            Request::BatchStart {
                project,
                sequences,
                expected_revision,
                key,
                no_launch,
                priority,
            } => {
                let root = self.path(&project)?;
                let inputs: Vec<_> = sequences
                    .into_iter()
                    .map(|sequence| jobs::RenderInput {
                        sequence,
                        priority,
                        expected_revision,
                        ffmpeg: self.backend.ffmpeg_path().into(),
                        ffprobe: self.backend.ffprobe_path().into(),
                        asr: None,
                        analysis: None,
                    })
                    .collect();
                let batch = Store::open(&root)?.enqueue_batch(&key, &inputs)?;
                if !no_launch {
                    self.launch(&root)?;
                }
                Ok(serde_json::to_value(batch)?)
            }
            Request::BatchStatus {
                project,
                id,
                wait_ms,
            } => {
                validate_job_wait(wait_ms)?;
                let store = Store::open_reader(&self.path(&project)?)?;
                let status = jobs::wait_status(
                    wait_ms,
                    || store.batch_snapshot(&id),
                    |status| status.complete,
                )?;
                Ok(serde_json::to_value(status)?)
            }
            Request::Delivery {
                project,
                id,
                destination,
            } => crate::delivery::package(&self.path(&project)?, &id, &self.path(&destination)?),
            Request::DeliveryCheck { project, id, brief } => {
                brief.validate()?;
                crate::delivery_check::check(&self.path(&project)?, &id, &brief, &self.backend)
            }
            Request::DeliveryPreflight {
                project,
                sequence,
                expected_revision,
                brief,
            } => {
                brief.validate()?;
                let snapshot = Store::open_reader(&self.path(&project)?)?.project()?;
                crate::delivery_check::preflight(&snapshot, &sequence, expected_revision, &brief)
            }
            Request::BatchDeliveryCheck { project, id, brief } => {
                brief.validate()?;
                crate::delivery_batch::check(&self.path(&project)?, &id, &brief, &self.backend)
            }
            Request::BatchDelivery {
                project,
                id,
                destination,
                brief,
            } => {
                brief.validate()?;
                crate::delivery_batch::package(
                    &self.path(&project)?,
                    &id,
                    &self.path(&destination)?,
                    &brief,
                    &self.backend,
                )
            }
            Request::ThumbnailCandidates {
                project,
                id,
                destination,
                selection,
            } => {
                selection.validate()?;
                crate::thumbnails::create(
                    &self.path(&project)?,
                    &id,
                    &self.path(&destination)?,
                    &selection,
                    &self.backend,
                )
            }
            Request::AgentMedia { media } => {
                let (metadata, content) = crate::mcp::media_request(self, media, "2025-11-25")?;
                Ok(json!({"metadata":metadata,"content":content}))
            }
            Request::ReviewImport {
                project,
                expected_revision,
                key,
                draft,
                dry_run,
            } => {
                draft.validate()?;
                crate::review_import::import(
                    &self.path(&project)?,
                    &draft,
                    expected_revision,
                    &key,
                    dry_run,
                )
            }
            Request::ChapterDraft {
                project,
                id,
                selections,
            } => crate::chapters::draft(&self.path(&project)?, &id, &selections),
            Request::Studio {
                project,
                edit,
                expected_revision,
                key,
                dry_run,
            } => Ok(serde_json::to_value(
                Store::open(&self.path(&project)?)?.studio(
                    &edit,
                    expected_revision,
                    &key,
                    dry_run,
                )?,
            )?),
            Request::Maintain {
                workspace,
                grace_seconds,
                dry_run,
            } => crate::storage::maintain(&self.path(&workspace)?, grace_seconds, dry_run),
            Request::StudioState {
                project,
                prefix,
                offset,
                limit,
            } => {
                if !(1..=100).contains(&limit) {
                    return Err(Error::Invalid("decision limit requires 1..100".into()));
                }
                let p = Store::open(&self.path(&project)?)?.project()?;
                let mut all = p
                    .extensions
                    .into_iter()
                    .filter(|(key, _)| key.starts_with(&prefix))
                    .collect::<Vec<_>>();
                all.sort_by(|a, b| a.0.cmp(&b.0));
                let total = all.len();
                let mut decisions = serde_json::Map::new();
                for (key, value) in all.into_iter().skip(offset as usize).take(limit as usize) {
                    let bytes = serde_json::to_vec(&value)?.len();
                    decisions.insert(key,if bytes<=65536 {value} else {json!({"omitted":true,"bytes":bytes,"assetId":value["assetId"],"language":value["language"],"provider":value["provider"],"detail":"use bounded transcript-search or an explicitly requested snapshot"})});
                }
                Ok(
                    json!({"revision":p.revision,"decisions":decisions,"nextOffset":if offset as usize+decisions.len()<total {Some(offset+limit)}else{None}}),
                )
            }
            Request::Reviews { project, sequence } => crate::studio::remap_reviews(
                &Store::open(&self.path(&project)?)?.project()?,
                &sequence,
            ),
            Request::Schema {} => Ok(serde_json::to_value(schemars::schema_for!(Request))?),
            Request::Capabilities {} => Ok(
                json!({"apiVersion":"1","version":env!("CARGO_PKG_VERSION"),"commands":["preview-range","quote-selects","screen-text","screen-search","content-qc","source-storyboard","budget-preview","host-readiness","agent-media","source-evidence","prepare-highlights","provider-search","provider-search-results","suggest-reframe","audio-cleanup","review-import","preview-word-alignment","accept-word-alignment","word-alignment","translation-context","plan-translation","batch-delivery-check","batch-delivery","thumbnail-candidates","chapter-draft","delivery-check","delivery-preflight","plan-edit","apply-edit-plan","assemble","edit-preflight","compare-outputs","maintain","analyze-start","library-export","library-import","import-url","interchange-export","interchange-import","catalog","verify-project","relink","cache-gc","backup-restore","batch-start","batch-status","delivery","studio","studio-state","reviews","resume","import","imports","transcribe-start","transcript-import","subtitle-import","transcript-search","compose","apply","restore","protect","unprotect","inspect","render-start","job-status","job-cancel","job-retry","artifact","backup"],"editOperations":EDITS,"media":{"output":"Composed SDR H.264/AAC; source-preserving Rec.709 or 10-bit PQ/HLG HEVC","source":"local SDR/PQ/HLG video/audio/image/font","hdr":"assemble color:preserve retains PQ/HLG in 10-bit HEVC; composed outputs tone map to Rec.709; Dolby Vision compatible base layer only","recommendedWorkflow":["source-storyboard","budget-preview","inspect","assemble","plan-edit","apply-edit-plan","edit-preflight","delivery-preflight","render-start","artifact","compare-outputs","chapter-draft","delivery-check","delivery"],"asr":{"provider":"local whisper.cpp","configured":self.asr.is_some(),"machineTextRequiresReview":true}},"analysisProviderConfigured":self.provider.is_some(),"renderAnimation":"opacity; linear/step position and constant-viewport crop; other channels refused", "downloadHosts":self.downloads.hosts,"limits":{"requestBytes":8388608,"analysisRangeMs":300000,"outputDurationSeconds":3600,"canvasPixelsPerAxis":4096,"parallelRendersPerProject":1,"jobWaitMs":jobs::MAX_WAIT_MS},"transports":["CLI JSON","MCP stdio"],"supportedPlatform":"Linux; local filesystem with locking"}),
            ),
            Request::AgentGuide {} => Ok(json!({"guide":include_str!("../AGENT_GUIDE.md")})),
            Request::Doctor {} => doctor(&self.backend),
            Request::HostReadiness { workspace } => {
                crate::host_readiness::check(self, &self.path(&workspace)?)
            }
            Request::Describe { capability } => {
                if !EDITS.contains(&capability.as_str()) {
                    return Err(Error::Invalid(
                        "operation is outside the supported editing surface".into(),
                    ));
                }
                operation_description(&capability)
            }
            Request::Create { project, name } => {
                let path = self.path(&project)?;
                Ok(serde_json::to_value(
                    Store::create(&path, &name)?.project()?,
                )?)
            }
            Request::Status { project } => Ok(serde_json::to_value(
                Store::open(&self.path(&project)?)?.project()?,
            )?),
            Request::Resume { project } => {
                let store = Store::open(&self.path(&project)?)?;
                let p = store.project()?;
                let jobs = job_list(&store, 10)?;
                Ok(
                    json!({"projectId":p.project_id,"name":p.name,"revision":p.revision,"outputs":p.sequences.iter().map(|s|json!({"id":s.id,"name":s.name,"width":s.canvas.width,"height":s.canvas.height,"frameRate":s.frame_rate,"trackCount":s.tracks.len()})).collect::<Vec<_>>(),"assets":p.assets.iter().take(100).map(|a|json!({"id":a.id,"kind":a.kind,"sha256":a.fingerprint.sha256,"duration":a.metadata.duration})).collect::<Vec<_>>(),"assetsTruncated":p.assets.len()>100,"protectedRanges":crate::policy::ranges(&p)?,"recentHistory":store.history_page(p.revision.saturating_sub(5),p.revision,5)?,"jobs":jobs}),
                )
            }
            Request::History {
                project,
                after,
                through,
                limit,
            } => {
                check_limit(limit)?;
                let store = Store::open(&self.path(&project)?)?;
                let revision = through.unwrap_or(store.project()?.revision);
                let mut items = store.history_page(after, revision, limit + 1)?;
                let more = items.len() > limit as usize;
                items.truncate(limit as usize);
                let next = if more {
                    items.last().and_then(|v| v["revision"].as_u64())
                } else {
                    None
                };
                Ok(json!({"revision":revision,"items":items,"nextAfter":next}))
            }
            Request::Diff { project, from, to } => {
                let store = Store::open(&self.path(&project)?)?;
                semantic_diff(
                    &serde_json::to_value(store.revision(from)?)?,
                    &serde_json::to_value(store.revision(to)?)?,
                )
            }
            Request::RequestOutcome { project, key } => {
                Ok(json!({"outcome":Store::open(&self.path(&project)?)?.request_outcome(&key)?}))
            }
            Request::Import {
                project,
                source,
                id,
                expected_revision,
                key,
            } => Ok(serde_json::to_value(media::import(
                &self.path(&project)?,
                &self.path(&source)?,
                &id,
                expected_revision,
                &key,
                &self.backend,
            )?)?),
            Request::Apply {
                project,
                batch,
                dry_run,
            } => {
                let batch: OperationBatch = crate::json::parse(&serde_json::to_vec(&batch)?)?;
                if batch.operations.len() > 5000 {
                    return Err(Error::Invalid("batch exceeds 5000 operations".into()));
                }
                for op in &batch.operations {
                    if !EDITS.contains(&op.op.as_str()) {
                        return Err(Error::Invalid(format!(
                            "unsupported operation {}; managed assets must be imported",
                            op.op
                        )));
                    }
                }
                Ok(serde_json::to_value(
                    Store::open(&self.path(&project)?)?.apply(&batch, dry_run)?,
                )?)
            }
            Request::Restore {
                project,
                revision,
                expected_revision,
                key,
            } => Ok(serde_json::to_value(
                Store::open(&self.path(&project)?)?.restore(revision, expected_revision, &key)?,
            )?),
            Request::Unprotect {
                project,
                id,
                expected_revision,
                key,
            } => Ok(serde_json::to_value(
                Store::open(&self.path(&project)?)?.unprotect(&id, expected_revision, &key)?,
            )?),
            Request::Protect {
                project,
                range,
                expected_revision,
                key,
            } => Ok(serde_json::to_value(
                Store::open(&self.path(&project)?)?.protect(
                    serde_json::from_value(range)?,
                    expected_revision,
                    &key,
                )?,
            )?),
            Request::Assemble {
                project,
                edit,
                expected_revision,
                key,
                dry_run,
            } => Ok(serde_json::to_value(
                Store::open(&self.path(&project)?)?.assemble(
                    &edit,
                    expected_revision,
                    &key,
                    dry_run,
                )?,
            )?),
            Request::EditPreflight { project, sequence } => {
                let root = self.path(&project)?;
                let project = crate::preserve::resolve_metadata(
                    &Store::open(&root)?.project()?,
                    &root,
                    &self.backend,
                    &mut crate::process::Uncontrolled,
                )?;
                crate::assembly::preflight(&project, &sequence)
            }
            Request::CompareOutputs {
                project,
                baseline_job,
                candidate_job,
            } => crate::compare::compare_outputs(
                &self.path(&project)?,
                &baseline_job,
                &candidate_job,
            ),
            Request::SourceEvidence {
                project,
                expected_revision,
                query,
            } => {
                let root = self.path(&project)?;
                let snapshot = Store::open(&root)?.project()?;
                crate::discovery::evidence(
                    &snapshot,
                    &project,
                    &self.backend,
                    expected_revision,
                    &query,
                )
            }
            Request::PrepareHighlights {
                project,
                expected_revision,
                brief,
            } => {
                let root = self.path(&project)?;
                let snapshot = Store::open(&root)?.project()?;
                crate::discovery::prepare(
                    &snapshot,
                    &project,
                    &self.backend,
                    expected_revision,
                    &brief,
                )
            }
            Request::ProviderSearch {
                project,
                expected_revision,
                search,
            } => {
                let root = self.path(&project)?;
                let snapshot = Store::open(&root)?.project()?;
                crate::discovery::provider_search_request(
                    &snapshot,
                    &project,
                    &self.backend,
                    self.provider.as_ref(),
                    expected_revision,
                    &search,
                )
            }
            Request::ProviderSearchResults {
                project,
                expected_revision,
                job_id,
                output_prefix,
            } => {
                let root = self.path(&project)?;
                let snapshot = Store::open(&root)?.project()?;
                crate::discovery::provider_search_results(
                    &root,
                    &snapshot,
                    &project,
                    &self.backend,
                    expected_revision,
                    &job_id,
                    &output_prefix,
                )
            }
            Request::SuggestReframe {
                project,
                expected_revision,
                observations,
            } => {
                let root = self.path(&project)?;
                let snapshot = Store::open(&root)?.project()?;
                crate::smart_reframe::propose(&root, &snapshot, expected_revision, &observations)
            }
            Request::AudioCleanup {
                project,
                expected_revision,
                key,
                edit,
                dry_run,
            } => Ok(serde_json::to_value(crate::audio_cleanup::edit(
                &self.path(&project)?,
                &edit,
                expected_revision,
                &key,
                dry_run,
            )?)?),
            Request::PreviewWordAlignment {
                project,
                expected_revision,
                proposal,
            } => {
                let root = self.path(&project)?;
                let snapshot = Store::open(&root)?.project()?;
                crate::word_alignment::preview(&root, &snapshot, &proposal, expected_revision)
            }
            Request::AcceptWordAlignment {
                project,
                expected_revision,
                key,
                proposal,
                review,
                dry_run,
            } => Ok(serde_json::to_value(
                Store::open(&self.path(&project)?)?.accept_word_alignment(
                    &proposal,
                    &review,
                    expected_revision,
                    &key,
                    dry_run,
                )?,
            )?),
            Request::WordAlignment {
                project,
                asset_id,
                expected_revision,
                offset,
                limit,
            } => {
                let root = self.path(&project)?;
                let snapshot = Store::open(&root)?.project()?;
                crate::word_alignment::get(
                    &root,
                    &snapshot,
                    &asset_id,
                    expected_revision,
                    offset,
                    limit,
                )
            }
            Request::TranslationContext {
                project,
                sequence,
                expected_revision,
                offset,
                limit,
            } => {
                let snapshot = Store::open(&self.path(&project)?)?.project()?;
                crate::translation::context(&snapshot, &sequence, expected_revision, offset, limit)
            }
            Request::PlanTranslation {
                project,
                expected_revision,
                key,
                proposal,
            } => {
                let root = self.path(&project)?;
                crate::translation::plan(&root, &project, &proposal, expected_revision, &key)
            }
            Request::PlanEdit {
                project,
                plan,
                expected_revision,
            } => {
                let snapshot = Store::open(&self.path(&project)?)?.project()?;
                let mut report = crate::editorial::plan(&snapshot, &plan, expected_revision)?;
                for cut in report["cuts"].as_array_mut().expect("plan cuts") {
                    for window in cut["contextWindows"]
                        .as_array_mut()
                        .expect("source windows")
                    {
                        let task: crate::analysis::Task =
                            serde_json::from_value(window["previewRequest"]["task"].clone())?;
                        window["previewRequest"]["project"] = json!(project);
                        window["previewRequest"]["expectedRevision"] = json!(expected_revision);
                        window["previewRequest"]["key"] = json!(preview_job_key(
                            &self.backend,
                            task,
                            expected_revision,
                            &snapshot
                        )?);
                    }
                }
                report["guidance"] = json!(
                    "Execute each complete previewRequest, run its worker and retrieve the verified artifact. Keep a continuous baseline; planning changes no media or history"
                );
                Ok(report)
            }
            Request::ApplyEditPlan {
                project,
                plan,
                expected_revision,
                key,
                plan_sha256,
                dry_run,
            } => Ok(serde_json::to_value(
                Store::open(&self.path(&project)?)?.apply_edit_plan(
                    &plan,
                    expected_revision,
                    &key,
                    &plan_sha256,
                    dry_run,
                )?,
            )?),
            Request::Compose {
                project,
                edit,
                expected_revision,
                key,
                dry_run,
            } => Ok(serde_json::to_value(
                Store::open(&self.path(&project)?)?.compose(
                    &edit,
                    expected_revision,
                    &key,
                    dry_run,
                )?,
            )?),
            Request::TranscribeStart {
                project,
                asset_id,
                expected_revision,
                key,
                no_launch,
            } => {
                let config=self.asr.clone().ok_or_else(||Error::Invalid("local ASR is not configured; launch with --whisper, --whisper-model and --whisper-model-sha256, or import a reviewed transcript".into()))?;
                let root = self.path(&project)?;
                let mut store = Store::open(&root)?;
                store.project()?.require_asset(&asset_id)?;
                let job = store.enqueue(
                    &key,
                    &jobs::RenderInput {
                        sequence: "seq_main".into(),
                        priority: 0,
                        expected_revision,
                        ffmpeg: self.backend.ffmpeg_path().into(),
                        ffprobe: self.backend.ffprobe_path().into(),
                        asr: Some(crate::asr::Input { asset_id, config }),
                        analysis: None,
                    },
                )?;
                if !no_launch && job.state == "queued" {
                    self.launch(&root)?;
                }
                Ok(serde_json::to_value(job)?)
            }
            Request::SubtitleImport {
                project,
                asset_id,
                language,
                document,
                expected_revision,
                key,
                dry_run,
            } => crate::subtitles::import(
                &mut Store::open(&self.path(&project)?)?,
                asset_id,
                language,
                &document,
                expected_revision,
                &key,
                dry_run,
            ),
            Request::TranscriptImport {
                project,
                transcript,
                expected_revision,
                key,
            } => Ok(serde_json::to_value(
                Store::open(&self.path(&project)?)?.transcript_import(
                    transcript,
                    expected_revision,
                    &key,
                )?,
            )?),
            Request::TranscriptSearch {
                project,
                query,
                asset_id,
                across_cues,
                canonical_unicode,
                join_without_spaces,
                max_gap_ms,
                expected_revision,
                offset,
                limit,
            } => {
                check_limit(limit)?;
                let p = Store::open(&self.path(&project)?)?.project()?;
                if let Some(expected) = expected_revision
                    && expected != p.revision
                {
                    return Err(Error::Conflict {
                        expected,
                        current: p.revision,
                    });
                }
                let transcript = workflow::transcripts(&p)?;
                if across_cues {
                    if offset > 0 && expected_revision.is_none() {
                        return Err(Error::Invalid(
                            "phrase search continuation requires expectedRevision".into(),
                        ));
                    }
                    return phrase_search(
                        PhraseSearchContext {
                            project: &p,
                            project_path: &project,
                            backend: &self.backend,
                            transcripts: &transcript,
                            canonical_unicode,
                            join_without_spaces,
                        },
                        &query,
                        asset_id.as_deref(),
                        max_gap_ms,
                        offset,
                        limit,
                    );
                }
                if max_gap_ms.is_some() {
                    return Err(Error::Invalid("maxGapMs requires acrossCues".into()));
                }
                if canonical_unicode || join_without_spaces {
                    return Err(Error::Invalid(
                        "canonicalUnicode and joinWithoutSpaces require acrossCues".into(),
                    ));
                }
                let query = query.to_lowercase();
                let hits: Vec<_> = transcript
                    .iter()
                    .filter(|t| asset_id.as_ref().is_none_or(|id| *id == t.asset_id))
                    .flat_map(|t| {
                        t.cues
                            .iter()
                            .filter(|c| c.text.to_lowercase().contains(&query))
                            .map(|c| json!({"assetId":t.asset_id,"cue":c}))
                    })
                    .skip(offset as usize)
                    .take(limit as usize + 1)
                    .collect();
                let more = hits.len() > limit as usize;
                let items: Vec<_> = hits.into_iter().take(limit as usize).collect();
                Ok(
                    json!({"revision":p.revision,"items":items,"nextOffset":if more{Some(offset+limit)}else{None}}),
                )
            }
            Request::Inspect {
                project,
                asset_id,
                kind,
                start_ms,
                end_ms,
            } => inspect::inspect(
                &self.path(&project)?,
                &asset_id,
                kind,
                start_ms,
                end_ms,
                &self.backend,
            ),
            Request::Render { project, sequence } => {
                media::render(&self.path(&project)?, &sequence, &self.backend)
            }
            Request::RenderStart {
                project,
                sequence,
                expected_revision,
                key,
                no_launch,
                priority,
            } => {
                let root = self.path(&project)?;
                let job = Store::open(&root)?.enqueue(
                    &key,
                    &jobs::RenderInput {
                        sequence,
                        priority,
                        expected_revision,
                        ffmpeg: self.backend.ffmpeg_path().into(),
                        ffprobe: self.backend.ffprobe_path().into(),
                        asr: None,
                        analysis: None,
                    },
                )?;
                if !no_launch && job.state == "queued" {
                    self.launch(&root)?;
                }
                Ok(serde_json::to_value(job)?)
            }
            Request::Imports { project } => {
                Ok(json!(Store::open(&self.path(&project)?)?.imports()?))
            }
            Request::Jobs { project } => job_list(&Store::open(&self.path(&project)?)?, 100),
            Request::JobStatus {
                project,
                id,
                wait_ms,
            } => {
                validate_job_wait(wait_ms)?;
                let store = Store::open_reader(&self.path(&project)?)?;
                let job = jobs::wait_status(wait_ms, || store.job(&id), |job| !job.active())?;
                Ok(serde_json::to_value(job)?)
            }
            Request::JobCancel { project, id } => Ok(serde_json::to_value(
                Store::open(&self.path(&project)?)?.cancel_job(&id)?,
            )?),
            Request::JobRetry {
                project,
                id,
                no_launch,
            } => {
                let root = self.path(&project)?;
                let job = Store::open(&root)?.retry_job(&id)?;
                if !no_launch {
                    self.launch(&root)?;
                }
                Ok(serde_json::to_value(job)?)
            }
            Request::Artifacts { project } => {
                let jobs = job_list(&Store::open(&self.path(&project)?)?, 100)?;
                Ok(
                    json!({"artifacts":jobs.as_array().ok_or_else(||Error::Invalid("invalid job list".into()))?.iter().filter(|j|j["state"]=="succeeded").map(|j|&j["result"]).collect::<Vec<_>>(),"limit":100}),
                )
            }
            Request::Artifact {
                project,
                id,
                sheet,
                preview,
            } => {
                if sheet && preview {
                    return Err(Error::Invalid("choose either sheet or preview".into()));
                }
                let root = self.path(&project)?;
                let store = Store::open(&root)?;
                let job = store.job(&id)?;
                if job.state != "succeeded" {
                    return Err(Error::Invalid("job has no verified artifact".into()));
                }
                let result = job
                    .result
                    .ok_or_else(|| Error::Invalid("artifact result is missing".into()))?;
                if result["mimeType"] == "application/json" {
                    if preview {
                        return Err(Error::Invalid(
                            "preview retrieval requires a rendered video".into(),
                        ));
                    }
                    let path =
                        self.path(Path::new(result["path"].as_str().ok_or_else(|| {
                            Error::Invalid("transcript artifact path missing".into())
                        })?))?;
                    let hash = media::hash_file(&path)?;
                    if result["sha256"] != hash {
                        return Err(Error::Invalid("transcript artifact bytes changed".into()));
                    }
                    let report: Value = crate::json::read(&path)?;
                    let mut attachments = Vec::new();
                    if let Some(files) = report["files"].as_array() {
                        for file in files {
                            let name = file["name"].as_str().ok_or_else(|| {
                                Error::Invalid("analysis attachment name missing".into())
                            })?;
                            if Path::new(name).components().count() != 1 {
                                return Err(Error::Invalid(
                                    "invalid analysis attachment path".into(),
                                ));
                            }
                            let attachment = self.path(&path.with_file_name(name))?;
                            if media::hash_file(&attachment)? != file["sha256"] {
                                return Err(Error::Invalid(
                                    "analysis attachment bytes changed".into(),
                                ));
                            }
                            attachments.push(json!({"path":attachment,"sha256":file["sha256"],"bytes":std::fs::metadata(&attachment)?.len()}));
                        }
                    }
                    return Ok(
                        json!({"jobId":id,"path":path,"revision":job.revision,"sha256":hash,"bytes":std::fs::metadata(path)?.len(),"mimeType":"application/json","verified":true,"needsTextReview":result.get("assetId").is_some(),"attachments":attachments}),
                    );
                }
                let manifest_path = result["manifest"]
                    .as_str()
                    .ok_or_else(|| Error::Invalid("artifact manifest is missing".into()))?;
                let manifest: Value = crate::json::read(&self.path(Path::new(manifest_path))?)?;
                let separate_preview =
                    preview && manifest["delivery"]["reviewVideo"] == "review-sdr.mp4";
                let path = if sheet {
                    Path::new(manifest_path).with_file_name("sheet.png")
                } else if separate_preview {
                    Path::new(manifest_path).with_file_name("review-sdr.mp4")
                } else {
                    PathBuf::from(
                        result["path"]
                            .as_str()
                            .ok_or_else(|| Error::Invalid("artifact path is missing".into()))?,
                    )
                };
                let path = self.path(&path)?;
                let hash = media::hash_file(&path)?;
                if (if sheet {
                    &manifest["contactSheet"]["sha256"]
                } else if separate_preview {
                    &manifest["delivery"]["files"]
                        .as_array()
                        .and_then(|files| files.iter().find(|f| f["path"] == "review-sdr.mp4"))
                        .ok_or_else(|| Error::Invalid("preview verification is missing".into()))?["sha256"]
                } else {
                    &manifest["verification"]["sha256"]
                }) != &hash
                {
                    return Err(Error::Invalid(
                        "artifact bytes changed since verification".into(),
                    ));
                }
                Ok(
                    json!({"jobId":id,"path":path,"revision":job.revision,"sha256":hash,"bytes":std::fs::metadata(path)?.len(),"mimeType":if sheet{"image/png"}else{"video/mp4"},"verified":true,"manifest":manifest_path,"role":if sheet{"contact-sheet"}else if separate_preview{"sdr-review-preview"}else{"master"}}),
                )
            }
            Request::Backup {
                project,
                destination,
            } => media::backup(&self.path(&project)?, &self.path(&destination)?),
        }
    }
}
fn check_limit(limit: u32) -> Result<()> {
    if !(1..=100).contains(&limit) {
        return Err(Error::Invalid("limit must be 1..100".into()));
    }
    Ok(())
}

pub(crate) fn preview_job_key(
    backend: &FfmpegBackend,
    task: crate::analysis::Task,
    revision: u64,
    project: &agentcut_core::Project,
) -> Result<String> {
    let input = jobs::RenderInput {
        sequence: "seq_main".into(),
        priority: 0,
        expected_revision: revision,
        ffmpeg: backend.ffmpeg_path().into(),
        ffprobe: backend.ffprobe_path().into(),
        asr: None,
        analysis: Some(crate::analysis::Input {
            task,
            provider: None,
        }),
    };
    jobs::preview_input_key(&input, project)
}

// Phrase matching is literal after Unicode lowercasing and whitespace
// normalization. Optional canonical normalization applies separately to the
// query and each cue. A result identifies a cue span, not word alignment.
struct PhraseSearchContext<'a> {
    project: &'a agentcut_core::Project,
    project_path: &'a Path,
    backend: &'a FfmpegBackend,
    transcripts: &'a [workflow::Transcript],
    canonical_unicode: bool,
    join_without_spaces: bool,
}

fn phrase_search(
    context: PhraseSearchContext<'_>,
    query: &str,
    asset_id: Option<&str>,
    max_gap_ms: Option<u32>,
    offset: u32,
    limit: u32,
) -> Result<Value> {
    let PhraseSearchContext {
        project,
        project_path,
        backend,
        transcripts,
        canonical_unicode,
        join_without_spaces,
    } = context;
    const MAX_CUES: usize = 8;
    if query.len() > 1024 {
        return Err(Error::Invalid(
            "phrase query exceeds 1024 input bytes".into(),
        ));
    }
    let normalizer = icu_normalizer::ComposingNormalizerBorrowed::new_nfc();
    let normalized = |text: &str| {
        let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if canonical_unicode {
            // Lowercasing can create combining sequences, so normalize both
            // before and after it. Never rewrite the stored transcript.
            let canonical = normalizer.normalize(&collapsed);
            normalizer.normalize(&canonical.to_lowercase()).into_owned()
        } else {
            collapsed.to_lowercase()
        }
    };
    let query = normalized(query);
    if query.is_empty() || query.len() > 256 {
        return Err(Error::Invalid(
            "phrase query requires 1..256 normalized bytes".into(),
        ));
    }
    let gap = max_gap_ms.unwrap_or(2000);
    if gap > 5000 {
        return Err(Error::Invalid("maxGapMs must be 0..5000".into()));
    }
    let mut transcripts: Vec<_> = transcripts
        .iter()
        .filter(|t| asset_id.is_none_or(|id| id == t.asset_id))
        .collect();
    transcripts.sort_by(|a, b| {
        (&a.asset_id, &a.language, &a.provider).cmp(&(&b.asset_id, &b.language, &b.provider))
    });
    let mut items = Vec::new();
    let mut seen = 0_usize;
    'transcripts: for transcript in transcripts {
        let transcript_sha = transcript.version()?;
        let asset = project.require_asset(&transcript.asset_id)?;
        let source_sha = &asset.fingerprint.sha256;
        let cues = transcript.chronological_cues();
        for first in 0..cues.len() {
            let mut combined = normalized(&cues[first].text);
            let first_end = combined.len();
            let mut source_end = cues[first].end_ms;
            for last in first..(first + MAX_CUES).min(cues.len()) {
                let previous_len = combined.len();
                if last > first {
                    // Overlapping or nested cues may be simultaneous speakers;
                    // never invent a spoken order or bridge via an enclosing cue.
                    let previous_end = cues[last - 1].end_ms;
                    if cues[last].start_ms < previous_end
                        || cues[last].start_ms.saturating_sub(previous_end) > i64::from(gap)
                    {
                        break;
                    }
                    if !join_without_spaces {
                        combined.push(' ');
                    }
                    combined.push_str(&normalized(&cues[last].text));
                    source_end = source_end.max(cues[last].end_ms);
                }
                // For later cues the match must begin in the first cue and
                // extend into this new cue; each matching cue span appears once.
                let matched = if last == first {
                    combined.contains(&query)
                } else {
                    let mut earliest = previous_len.saturating_sub(query.len().saturating_sub(1));
                    while earliest < first_end && !combined.is_char_boundary(earliest) {
                        earliest += 1;
                    }
                    earliest < first_end
                        && combined[earliest..first_end]
                            .char_indices()
                            .any(|(relative, _)| {
                                let at = earliest + relative;
                                at + query.len() > previous_len + usize::from(!join_without_spaces)
                                    && combined[at..].starts_with(&query)
                            })
                };
                if matched && seen >= offset as usize {
                    let before = first.checked_sub(1).map(|index| cues[index]).filter(|cue| {
                        cues[first].start_ms >= cue.end_ms
                            && cues[first].start_ms.saturating_sub(cue.end_ms) <= i64::from(gap)
                    });
                    let after = cues.get(last + 1).copied().filter(|cue| {
                        cue.start_ms >= source_end
                            && cue.start_ms.saturating_sub(source_end) <= i64::from(gap)
                    });
                    let matched_cues = &cues[first..=last];
                    let (preview, preview_reason) = if asset.metadata.video.is_none() {
                        (None, Some("source-not-video"))
                    } else if source_sha.is_none() {
                        (None, Some("source-hash-unavailable"))
                    } else if let Some(duration) = asset.metadata.duration {
                        if let Ok(duration_ms) = duration
                            .rescale_to(workflow::time(0).rate, agentcut_core::RoundingMode::Floor)
                        {
                            let duration_ms = duration_ms.value;
                            let match_start = cues[first].start_ms;
                            let match_duration = source_end.saturating_sub(match_start);
                            if source_end > duration_ms || match_start < 0 || match_duration <= 0 {
                                (None, Some("match-outside-source"))
                            } else if match_duration > 300_000 {
                                (None, Some("match-exceeds-proxy-limit"))
                            } else {
                                // Keep the entire match and use the remaining
                                // five-minute budget for up to 1s of context on
                                // each side. Shorten context, never the match.
                                let budget = 300_000 - match_duration;
                                let available_before = match_start.min(1000);
                                let available_after =
                                    duration_ms.saturating_sub(source_end).min(1000);
                                let initial_before = available_before.min(budget / 2);
                                let after = available_after.min(budget - initial_before);
                                let before = available_before.min(budget - after);
                                let start_ms = match_start - before;
                                let end_ms = source_end + after;
                                let task = crate::analysis::Task::Proxy {
                                    asset_id: transcript.asset_id.clone(),
                                    start_ms,
                                    end_ms,
                                    width: 1280,
                                    height: 1280,
                                };
                                // Use the entire frozen job input, including backend paths,
                                // so distinct clients cannot collide on a generated key.
                                let key = preview_job_key(
                                    backend,
                                    task.clone(),
                                    project.revision,
                                    project,
                                )?;
                                (
                                    Some(
                                        json!({"command":"analyze-start","project":project_path,"expectedRevision":project.revision,
                                    "key":key,"noLaunch":true,"priority":0,"task":task}),
                                    ),
                                    None,
                                )
                            }
                        } else {
                            (None, Some("source-duration-unrepresentable"))
                        }
                    } else {
                        (None, Some("source-duration-unavailable"))
                    };
                    items.push(json!({
                        "assetId":transcript.asset_id,
                        "sourceSha256":source_sha,
                        "transcript":{"sha256":transcript_sha,"language":transcript.language,"provider":transcript.provider},
                        "sourceStartMs":cues[first].start_ms,"sourceEndMs":source_end,
                        "matchedCueIds":matched_cues.iter().map(|cue| &cue.id).collect::<Vec<_>>(),
                        "matchedCues":matched_cues,"contextBefore":before,"contextAfter":after,
                        "previewRequest":preview,"previewUnavailableReason":preview_reason,
                    }));
                    if items.len() > limit as usize {
                        break 'transcripts;
                    }
                }
                if matched {
                    seen += 1;
                }
                // A phrase beginning in the first cue can no longer reach a
                // future cue after this many following bytes have been seen.
                if combined.len() - first_end >= query.len() {
                    break;
                }
            }
        }
    }
    let more = items.len() > limit as usize;
    items.truncate(limit as usize);
    let next = if more {
        Some(
            offset
                .checked_add(limit)
                .ok_or_else(|| Error::Invalid("search offset exceeds supported range".into()))?,
        )
    } else {
        None
    };
    let mut response = json!({"revision":project.revision,"mode":"across-cues","items":items,"nextOffset":next,
        "maxGapMs":gap,"maxMatchedCues":MAX_CUES,
        "guidance":"Literal cue text match; timestamps cover whole cues and are not word alignment. Listen to source context before editing."});
    if canonical_unicode || join_without_spaces {
        response["matchOptions"] =
            json!({"canonicalUnicode":canonical_unicode,"joinWithoutSpaces":join_without_spaces});
    }
    Ok(response)
}

fn job_list(store: &Store, limit: u32) -> Result<Value> {
    let mut stmt = store
        .conn
        .prepare("SELECT id FROM jobs ORDER BY rowid DESC LIMIT ?1")?;
    let ids = stmt.query_map([limit], |r| r.get::<_, String>(0))?;
    let mut jobs = Vec::new();
    for id in ids {
        jobs.push(store.job(&id?)?);
    }
    Ok(serde_json::to_value(jobs)?)
}
pub fn envelope(result: Result<Value>) -> Value {
    match result {
        Ok(value) => json!({"ok":true,"apiVersion":"1","result":value}),
        Err(error) => {
            let details = match &error {
                Error::Conflict { expected, current } => {
                    json!({"expectedRevision":expected,"currentRevision":current})
                }
                _ => json!({}),
            };
            json!({"ok":false,"apiVersion":"1","error":{"code":error.code(),"message":error.to_string(),"details":details,"retryable":matches!(error,Error::Timeout|Error::Execution{..})}})
        }
    }
}
fn semantic_diff(from: &Value, to: &Value) -> Result<Value> {
    fn entities(p: &Value) -> std::collections::BTreeMap<String, Value> {
        let mut out = std::collections::BTreeMap::new();
        for field in ["assets", "sequences"] {
            if let Some(items) = p[field].as_array() {
                for item in items {
                    if let Some(id) = item["id"].as_str() {
                        out.insert(id.into(), item.clone());
                    }
                    if let Some(tracks) = item["tracks"].as_array() {
                        for track in tracks {
                            if let Some(id) = track["id"].as_str() {
                                out.insert(id.into(), track.clone());
                            }
                            if let Some(items) = track["items"].as_array() {
                                for item in items {
                                    if let Some(id) = item["id"].as_str() {
                                        out.insert(id.into(), item.clone());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        out
    }
    let a = entities(from);
    let b = entities(to);
    let created: Vec<_> = b.keys().filter(|id| !a.contains_key(*id)).collect();
    let removed: Vec<_> = a.keys().filter(|id| !b.contains_key(*id)).collect();
    let changed: Vec<_> = a
        .keys()
        .filter(|id| b.contains_key(*id) && a.get(*id) != b.get(*id))
        .collect();
    Ok(
        json!({"fromRevision":from["revision"],"toRevision":to["revision"],"name":{"from":from["name"],"to":to["name"]},"createdIds":created,"removedIds":removed,"changedIds":changed}),
    )
}
fn operation_description(operation: &str) -> Result<Value> {
    let time = json!({"value":30,"rate":{"numerator":30,"denominator":1}});
    let params = match operation {
        "project.rename" => json!({"name":"New name"}),
        "sequence.add" => {
            json!({"id":"output","name":"Output","width":1080,"height":1920,"frameRate":{"numerator":30,"denominator":1}})
        }
        "sequence.set" => json!({"name":"Updated output"}),
        "track.add" => json!({"id":"video","sequence":"output","type":"video"}),
        "track.set" => json!({"enabled":true,"muted":false}),
        "clip.add" => {
            json!({"id":"clip","asset":"source","track":"video","at":time,"sourceIn":time,"duration":time,"fit":"cover"})
        }
        "item.set" => json!({"property":"text.style.fontSize","value":48}),
        "item.move" => json!({"to":time,"collision":"reject"}),
        "item.remove" => json!({"ripple":"none"}),
        "text.add" | "caption.add" => {
            json!({"id":"caption","track":"captions","at":time,"duration":time,"text":"Literal caption"})
        }
        "item.trim" => json!({"sourceIn":time}),
        "item.split" => json!({"at":time,"leftId":"left","rightId":"right"}),
        "item.duplicate" => json!({"id":"copy","at":time}),
        "track.reorder" => json!({"position":1}),
        "effect.add" => json!({"id":"gain","effect":"audio.gain","params":{"gainDb":-3}}),
        "effect.set" => json!({"enabled":false}),
        "keyframe.set" => {
            json!({"property":"transform.position","at":time,"value":{"x":180,"y":320},"interpolation":"linear"})
        }
        "keyframe.remove" => json!({"property":"transform.position"}),
        "bus.add" => json!({"id":"dialogue","sequence":"output","gainDb":0}),
        "bus.set" => json!({"gainDb":-3}),
        "transition.add" => {
            json!({"id":"dissolve","sequence":"output","left":"left","right":"right","type":"video.transition.crossfade","duration":time,"handlePolicy":"reject"})
        }
        "marker.add" => json!({"id":"note","sequence":"output","at":time,"name":"Review"}),
        "track.remove" | "effect.remove" | "bus.remove" | "transition.remove" | "marker.remove" => {
            json!({})
        }
        _ => return Err(Error::Invalid("unsupported operation".into())),
    };
    let target_required = matches!(
        operation,
        "sequence.set"
            | "track.set"
            | "item.set"
            | "item.move"
            | "item.remove"
            | "item.trim"
            | "item.split"
            | "item.duplicate"
            | "track.reorder"
            | "track.remove"
            | "effect.add"
            | "effect.set"
            | "effect.remove"
            | "keyframe.set"
            | "keyframe.remove"
            | "bus.set"
            | "bus.remove"
            | "transition.remove"
            | "marker.remove"
    );
    let mut example = json!({"id":"edit-1","op":operation,"params":params});
    if target_required {
        example["target"] = json!("existing-entity-id");
    }
    let properties: Value = if operation == "item.set" {
        serde_json::to_value(agentcut_core::capabilities::property_registry())?
    } else {
        json!([])
    };
    Ok(
        json!({"operation":operation,"targetRequired":target_required,"example":example,"itemProperties":properties,"validation":"The pinned domain engine validates parameters, IDs, time ranges, collisions and media references. Use apply dryRun against the current revision before committing unfamiliar edits.","coreRevision":"20ecdffc9d770bc280b294ee00414cafe4ce36ed","effects":agentcut_core::capabilities::registry().iter().filter(|c| c.id.starts_with("audio.") || c.id.starts_with("video.") || c.id.starts_with("transition.")).collect::<Vec<_>>()}),
    )
}

fn doctor(backend: &FfmpegBackend) -> Result<Value> {
    let version = crate::process::run(
        Command::new(backend.ffmpeg_path()).arg("-version"),
        Duration::from_secs(10),
        &mut crate::process::Uncontrolled,
    )?;
    crate::process::run(
        Command::new(backend.ffprobe_path()).arg("-version"),
        Duration::from_secs(10),
        &mut crate::process::Uncontrolled,
    )?;
    let filters = crate::process::run(
        Command::new(backend.ffmpeg_path()).args(["-filters"]),
        Duration::from_secs(10),
        &mut crate::process::Uncontrolled,
    )?;
    let filters = String::from_utf8_lossy(&filters.stdout);
    for required in [
        "drawtext",
        "zscale",
        "tonemap",
        "loudnorm",
        "sidechaincompress",
        "afade",
    ] {
        if !filters
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some(required))
        {
            return Err(Error::Invalid(format!(
                "configured FFmpeg lacks required filter {required}"
            )));
        }
    }
    let directory = std::env::temp_dir().join(format!("avw-doctor-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory)?;
    let path = directory.join("test.mp4");
    let outcome = (|| {
        crate::process::run(
            Command::new(backend.ffmpeg_path())
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=c=black:s=64x64:r=30:d=0.2",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:duration=0.2",
                    "-vf",
                    "drawtext=text=AVW:fontsize=12",
                    "-c:v",
                    "libx264",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                    "-shortest",
                ])
                .arg(&path),
            Duration::from_secs(30),
            &mut crate::process::Uncontrolled,
        )?;
        crate::process::run(
            Command::new(backend.ffmpeg_path())
                .args(["-v", "error", "-xerror", "-i"])
                .arg(&path)
                .args(["-f", "null", "-"]),
            Duration::from_secs(30),
            &mut crate::process::Uncontrolled,
        )?;
        let hdr = match crate::preserve::doctor(backend, &directory) {
            Ok(value) => value,
            Err(error) => json!({"ready":false,"reason":error.to_string()}),
        };
        Ok(
            json!({"ready":true,"ffmpeg":String::from_utf8_lossy(&version.stdout).lines().next(),"checks":["ffprobe","H.264/AAC encode","drawtext captions","required HDR/audio filters","full output decode"],"sourcePreservingHdr":hdr,"optionalGpuRequired":false}),
        )
    })();
    let _ = std::fs::remove_dir_all(directory);
    outcome
}

pub(crate) fn changed_ids(
    from: &agentcut_core::Project,
    to: &agentcut_core::Project,
) -> Result<Vec<String>> {
    let diff = semantic_diff(&serde_json::to_value(from)?, &serde_json::to_value(to)?)?;
    Ok(serde_json::from_value(diff["changedIds"].clone())?)
}

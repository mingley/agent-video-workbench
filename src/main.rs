use agent_video_workbench::{
    Result,
    service::{Request, Service},
};
use clap::{Parser, Subcommand};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "avw",
    version,
    about = "Persistent agent-operated video workbench"
)]
struct Cli {
    #[arg(long, default_value = "ffmpeg", global = true)]
    ffmpeg: PathBuf,
    #[arg(long, default_value = "ffprobe", global = true)]
    ffprobe: PathBuf,
    #[arg(long, global = true)]
    workspace: Option<PathBuf>,
    #[arg(long, global=true, requires_all=["whisper_model","whisper_model_sha256"])]
    whisper: Option<PathBuf>,
    #[arg(long, global = true, requires = "whisper")]
    whisper_model: Option<PathBuf>,
    #[arg(long, global = true, requires = "whisper")]
    whisper_model_sha256: Option<String>,
    #[arg(long, global = true, default_value = "en")]
    whisper_language: String,
    #[arg(long, global = true)]
    download_host: Vec<String>,
    #[arg(long, global = true)]
    download_loopback_http: bool,
    #[arg(long, global = true)]
    analysis_provider: Option<PathBuf>,
    /// Print one result field using a JSON Pointer (strings are unquoted).
    /// Errors retain the normal JSON envelope. Not available for MCP stdio.
    #[arg(long, global = true)]
    result_pointer: Option<String>,
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand, Serialize)]
#[serde(
    tag = "command",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
enum Action {
    Doctor,
    HostReadiness {
        #[arg(value_name = "WORKSPACE")]
        directory: PathBuf,
    },
    Catalog {
        workspace: PathBuf,
        #[arg(long, default_value = "")]
        query: String,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    Maintain {
        workspace: PathBuf,
        #[arg(long, default_value_t = 86400)]
        grace_seconds: u64,
        #[arg(long,default_value_t=true,action=clap::ArgAction::Set)]
        dry_run: bool,
    },
    VerifyProject {
        project: PathBuf,
    },
    Relink {
        project: PathBuf,
        source: PathBuf,
        #[arg(long)]
        sha256: String,
    },
    CacheGc {
        project: PathBuf,
        #[arg(long, default_value_t = 86400)]
        grace_seconds: u64,
        #[arg(long,default_value_t=true,action=clap::ArgAction::Set)]
        dry_run: bool,
    },
    BackupRestore {
        source: PathBuf,
        destination: PathBuf,
    },
    BatchStart {
        project: PathBuf,
        #[arg(long, value_delimiter = ',')]
        sequences: Vec<String>,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
        #[arg(long)]
        no_launch: bool,
        #[arg(long, default_value_t = 0)]
        priority: i32,
    },
    BatchStatus {
        project: PathBuf,
        id: String,
        /// Wait up to this many milliseconds for the batch to finish (max 20000).
        #[arg(long, default_value_t = 0)]
        wait_ms: u32,
    },
    Delivery {
        project: PathBuf,
        id: String,
        destination: PathBuf,
    },
    Studio {
        project: PathBuf,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
        #[arg(long)]
        dry_run: bool,
    },
    StudioState {
        project: PathBuf,
        #[arg(long, default_value = "avw.")]
        prefix: String,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    Reviews {
        project: PathBuf,
        #[arg(long, default_value = "seq_main")]
        sequence: String,
    },
    CompareOutputs {
        project: PathBuf,
        baseline_job: String,
        candidate_job: String,
    },
    ChapterDraft {
        project: PathBuf,
        id: String,
        #[arg(long)]
        request: PathBuf,
    },
    DeliveryCheck {
        project: PathBuf,
        id: String,
        #[arg(long)]
        request: PathBuf,
    },
    /// Compare a delivery brief with the current plan before starting a render.
    DeliveryPreflight {
        project: PathBuf,
        sequence: String,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        request: PathBuf,
    },
    BatchDeliveryCheck {
        project: PathBuf,
        id: String,
        #[arg(long)]
        request: PathBuf,
    },
    BatchDelivery {
        project: PathBuf,
        id: String,
        destination: PathBuf,
        #[arg(long)]
        request: PathBuf,
    },
    ThumbnailCandidates {
        project: PathBuf,
        id: String,
        destination: PathBuf,
        #[arg(long)]
        request: PathBuf,
    },
    AgentMedia {
        #[arg(long)]
        request: PathBuf,
    },
    SourceStoryboard {
        project: PathBuf,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        key: String,
        #[arg(long)]
        no_launch: bool,
        #[arg(long, default_value_t = 0)]
        priority: i32,
    },
    BudgetPreview {
        project: PathBuf,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        key: String,
        #[arg(long)]
        no_launch: bool,
        #[arg(long, default_value_t = 0)]
        priority: i32,
    },
    /// Export editable cuts and synchronized audio as an OpenTimelineIO document.
    InterchangeExport {
        project: PathBuf,
        sequence: String,
    },
    /// Import an OTIO document as a new sequence using already managed media.
    InterchangeImport {
        project: PathBuf,
        id: String,
        #[arg(long)]
        document: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        key: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        format_from_sequence: Option<String>,
    },
    /// Assemble selected transcript passages into a single editable plan.
    QuoteSelects {
        project: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        request: PathBuf,
    },
    /// Find a literal phrase in completed on-screen text indexes.
    ScreenSearch {
        project: PathBuf,
        query: String,
        #[arg(long, value_delimiter = ',')]
        job_ids: Vec<String>,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// Locate black, frozen and silent sections of a verified render.
    ContentQc {
        project: PathBuf,
        id: String,
        #[arg(long, default_value_t = 1000)]
        min_duration_ms: u32,
    },
    /// Render the half-open output frame range to a new MP4.
    PreviewRange {
        project: PathBuf,
        sequence: String,
        destination: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        start_frame: i64,
        #[arg(long)]
        end_frame: i64,
    },
    /// Queue timestamped on-screen text recognition for a bounded source window.
    ScreenText {
        project: PathBuf,
        asset_id: String,
        #[arg(long)]
        start_ms: i64,
        #[arg(long)]
        end_ms: i64,
        #[arg(long, default_value_t = 2000)]
        sample_every_ms: u32,
        #[arg(long, default_value = "eng")]
        language: String,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        key: String,
        #[arg(long)]
        no_launch: bool,
    },
    SourceEvidence {
        project: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        request: PathBuf,
    },
    PrepareHighlights {
        project: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        request: PathBuf,
    },
    ProviderSearch {
        project: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        request: PathBuf,
    },
    ProviderSearchResults {
        project: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        job_id: String,
        #[arg(long)]
        output_prefix: String,
    },
    SuggestReframe {
        project: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        request: PathBuf,
    },
    AudioCleanup {
        project: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        dry_run: bool,
    },
    ReviewImport {
        project: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        dry_run: bool,
    },
    PreviewWordAlignment {
        project: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        request: PathBuf,
    },
    AcceptWordAlignment {
        project: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        review: PathBuf,
        #[arg(long)]
        dry_run: bool,
    },
    WordAlignment {
        project: PathBuf,
        #[arg(long)]
        asset_id: String,
        #[arg(long)]
        expected_revision: Option<u64>,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    TranslationContext {
        project: PathBuf,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    PlanTranslation {
        project: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
        #[arg(long)]
        request: PathBuf,
    },
    Mcp {
        #[arg(long)]
        root: PathBuf,
    },
    Request {
        file: PathBuf,
    },
    Schema,
    AgentGuide,
    Resume {
        project: PathBuf,
    },
    RequestOutcome {
        project: PathBuf,
        key: String,
    },
    Assemble {
        project: PathBuf,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
        #[arg(long)]
        dry_run: bool,
    },
    EditPreflight {
        project: PathBuf,
        #[arg(long, default_value = "seq_main")]
        sequence: String,
    },
    PlanEdit {
        project: PathBuf,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        expected_revision: u64,
    },
    ApplyEditPlan {
        project: PathBuf,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
        #[arg(long)]
        plan_sha256: String,
        #[arg(long)]
        dry_run: bool,
    },
    Compose {
        project: PathBuf,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
        #[arg(long)]
        dry_run: bool,
    },
    TranscribeStart {
        project: PathBuf,
        #[arg(long)]
        asset_id: String,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
        #[arg(long)]
        no_launch: bool,
    },
    /// Import source captions from an SRT or WebVTT file. Use - to read standard input.
    SubtitleImport {
        project: PathBuf,
        asset_id: String,
        file: PathBuf,
        #[arg(long)]
        language: String,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        key: String,
        #[arg(long)]
        dry_run: bool,
    },
    TranscriptImport {
        project: PathBuf,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
    },
    TranscriptSearch {
        project: PathBuf,
        query: String,
        #[arg(long)]
        asset_id: Option<String>,
        #[arg(long)]
        across_cues: bool,
        #[arg(long, requires = "across_cues")]
        canonical_unicode: bool,
        #[arg(long, requires = "across_cues")]
        join_without_spaces: bool,
        #[arg(long, requires = "across_cues")]
        max_gap_ms: Option<u32>,
        #[arg(long)]
        expected_revision: Option<u64>,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    Inspect {
        project: PathBuf,
        #[arg(long)]
        asset_id: String,
        #[arg(long, default_value = "metadata")]
        kind: String,
        #[arg(long, default_value_t = 0)]
        start_ms: i64,
        #[arg(long)]
        end_ms: Option<i64>,
    },
    Artifacts {
        project: PathBuf,
    },
    Artifact {
        project: PathBuf,
        id: String,
        #[arg(long)]
        sheet: bool,
        #[arg(long)]
        preview: bool,
    },
    Worker {
        project: PathBuf,
        #[arg(long, default_value_t = 0)]
        idle_seconds: u64,
    },
    RenderStart {
        project: PathBuf,
        #[arg(long, default_value = "seq_main")]
        sequence: String,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
        #[arg(long)]
        no_launch: bool,
        #[arg(long, default_value_t = 0)]
        priority: i32,
    },
    JobStatus {
        project: PathBuf,
        id: String,
        /// Wait up to this many milliseconds for the job to finish (max 20000).
        #[arg(long, default_value_t = 0)]
        wait_ms: u32,
    },
    JobCancel {
        project: PathBuf,
        id: String,
    },
    JobRetry {
        project: PathBuf,
        id: String,
        #[arg(long)]
        no_launch: bool,
    },
    Imports {
        project: PathBuf,
    },
    Jobs {
        project: PathBuf,
    },
    Backup {
        project: PathBuf,
        destination: PathBuf,
    },
    Unprotect {
        project: PathBuf,
        id: String,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
    },
    Protect {
        project: PathBuf,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
    },
    Capabilities,
    Describe {
        capability: String,
    },
    Import {
        project: PathBuf,
        source: PathBuf,
        #[arg(long)]
        id: String,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
    },
    Render {
        project: PathBuf,
        #[arg(long, default_value = "seq_main")]
        sequence: String,
    },
    Create {
        project: PathBuf,
        #[arg(long)]
        name: String,
    },
    Status {
        project: PathBuf,
    },
    History {
        project: PathBuf,
    },
    Apply {
        project: PathBuf,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        dry_run: bool,
    },
    Restore {
        project: PathBuf,
        #[arg(long)]
        revision: u64,
        #[arg(long)]
        expected_revision: u64,
        /// Idempotency key: use 8–200 ASCII characters; reuse only for the same request.
        #[arg(long)]
        key: String,
    },
    Diff {
        project: PathBuf,
        #[arg(long)]
        from: u64,
        #[arg(long)]
        to: u64,
    },
}

fn input_bytes(file: &std::path::Path) -> Result<Vec<u8>> {
    use std::io::Read;
    if file.as_os_str() != "-" {
        return agent_video_workbench::json::read_bytes(file);
    }
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(agent_video_workbench::json::MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn execute(cli: Cli) -> Result<Value> {
    let asr = asr_config(&cli)?;
    let provider = provider_config(&cli)?;
    let service = Service {
        root: cli.workspace,
        backend: agent_video_workbench::media::backend(cli.ffmpeg.clone(), cli.ffprobe.clone()),
        executable: std::env::current_exe()?,
        asr,
        provider,
        downloads: agent_video_workbench::transfer::Policy {
            hosts: cli.download_host.clone(),
            allow_loopback_http: cli.download_loopback_http,
        },
    };
    let request = match cli.command {
        Action::HostReadiness { directory } => Request::HostReadiness {
            workspace: directory,
        },
        Action::Worker {
            project,
            idle_seconds,
        } => {
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let signal = stop.clone();
            ctrlc::set_handler(move || signal.store(true, std::sync::atomic::Ordering::Relaxed))
                .map_err(|e| agent_video_workbench::Error::Invalid(e.to_string()))?;
            return agent_video_workbench::jobs::worker(&project, stop, idle_seconds);
        }
        Action::Request { file } => agent_video_workbench::json::parse(&input_bytes(&file)?)?,
        Action::SubtitleImport {
            project,
            asset_id,
            file,
            language,
            expected_revision,
            key,
            dry_run,
        } => {
            let bytes = input_bytes(&file)?;
            let document = String::from_utf8(bytes).map_err(|_| {
                agent_video_workbench::Error::Invalid("subtitle document must be UTF-8".into())
            })?;
            Request::SubtitleImport {
                project,
                asset_id,
                language,
                document,
                expected_revision,
                key,
                dry_run,
            }
        }
        Action::Studio {
            project,
            request,
            expected_revision,
            key,
            dry_run,
        } => Request::Studio {
            project,
            edit: agent_video_workbench::json::read(&request)?,
            expected_revision,
            key,
            dry_run,
        },
        Action::ChapterDraft {
            project,
            id,
            request,
        } => Request::ChapterDraft {
            project,
            id,
            selections: agent_video_workbench::json::read(&request)?,
        },
        Action::DeliveryCheck {
            project,
            id,
            request,
        } => Request::DeliveryCheck {
            project,
            id,
            brief: agent_video_workbench::json::read(&request)?,
        },
        Action::DeliveryPreflight {
            project,
            sequence,
            expected_revision,
            request,
        } => Request::DeliveryPreflight {
            project,
            sequence,
            expected_revision,
            brief: agent_video_workbench::json::read(&request)?,
        },
        Action::BatchDeliveryCheck {
            project,
            id,
            request,
        } => Request::BatchDeliveryCheck {
            project,
            id,
            brief: agent_video_workbench::json::read(&request)?,
        },
        Action::BatchDelivery {
            project,
            id,
            destination,
            request,
        } => Request::BatchDelivery {
            project,
            id,
            destination,
            brief: agent_video_workbench::json::read(&request)?,
        },
        Action::ThumbnailCandidates {
            project,
            id,
            destination,
            request,
        } => Request::ThumbnailCandidates {
            project,
            id,
            destination,
            selection: agent_video_workbench::json::read(&request)?,
        },
        Action::AgentMedia { request } => Request::AgentMedia {
            media: agent_video_workbench::json::read(&request)?,
        },
        Action::SourceStoryboard {
            project,
            request,
            expected_revision,
            key,
            no_launch,
            priority,
        } => Request::SourceStoryboard {
            project,
            request: agent_video_workbench::json::read(&request)?,
            expected_revision,
            key,
            no_launch,
            priority,
        },
        Action::BudgetPreview {
            project,
            request,
            expected_revision,
            key,
            no_launch,
            priority,
        } => Request::BudgetPreview {
            project,
            request: agent_video_workbench::json::read(&request)?,
            expected_revision,
            key,
            no_launch,
            priority,
        },
        Action::InterchangeImport {
            project,
            id,
            document,
            expected_revision,
            key,
            dry_run,
            format_from_sequence,
        } => Request::InterchangeImport {
            project,
            id,
            document: agent_video_workbench::json::read(&document)?,
            expected_revision,
            key,
            dry_run,
            format_from_sequence,
        },
        Action::QuoteSelects {
            project,
            expected_revision,
            request,
        } => Request::QuoteSelects {
            project,
            expected_revision,
            request: agent_video_workbench::json::read(&request)?,
        },
        Action::SourceEvidence {
            project,
            expected_revision,
            request,
        } => Request::SourceEvidence {
            project,
            expected_revision,
            query: agent_video_workbench::json::read(&request)?,
        },
        Action::PrepareHighlights {
            project,
            expected_revision,
            request,
        } => Request::PrepareHighlights {
            project,
            expected_revision,
            brief: agent_video_workbench::json::read(&request)?,
        },
        Action::ProviderSearch {
            project,
            expected_revision,
            request,
        } => Request::ProviderSearch {
            project,
            expected_revision,
            search: agent_video_workbench::json::read(&request)?,
        },
        Action::SuggestReframe {
            project,
            expected_revision,
            request,
        } => Request::SuggestReframe {
            project,
            expected_revision,
            observations: agent_video_workbench::json::read(&request)?,
        },
        Action::AudioCleanup {
            project,
            expected_revision,
            key,
            request,
            dry_run,
        } => Request::AudioCleanup {
            project,
            expected_revision,
            key,
            edit: agent_video_workbench::json::read(&request)?,
            dry_run,
        },
        Action::ReviewImport {
            project,
            expected_revision,
            key,
            request,
            dry_run,
        } => Request::ReviewImport {
            project,
            expected_revision,
            key,
            draft: agent_video_workbench::json::read(&request)?,
            dry_run,
        },
        Action::PreviewWordAlignment {
            project,
            expected_revision,
            request,
        } => Request::PreviewWordAlignment {
            project,
            expected_revision,
            proposal: agent_video_workbench::json::read(&request)?,
        },
        Action::AcceptWordAlignment {
            project,
            expected_revision,
            key,
            request,
            review,
            dry_run,
        } => Request::AcceptWordAlignment {
            project,
            expected_revision,
            key,
            proposal: agent_video_workbench::json::read(&request)?,
            review: agent_video_workbench::json::read(&review)?,
            dry_run,
        },
        Action::PlanTranslation {
            project,
            expected_revision,
            key,
            request,
        } => Request::PlanTranslation {
            project,
            expected_revision,
            key,
            proposal: agent_video_workbench::json::read(&request)?,
        },
        Action::Apply {
            project,
            request,
            dry_run,
        } => Request::Apply {
            project,
            batch: agent_video_workbench::json::read(&request)?,
            dry_run,
        },
        Action::Protect {
            project,
            request,
            expected_revision,
            key,
        } => Request::Protect {
            project,
            range: agent_video_workbench::json::read(&request)?,
            expected_revision,
            key,
        },
        Action::Assemble {
            project,
            request,
            expected_revision,
            key,
            dry_run,
        } => Request::Assemble {
            project,
            edit: agent_video_workbench::json::read(&request)?,
            expected_revision,
            key,
            dry_run,
        },
        Action::Compose {
            project,
            request,
            expected_revision,
            key,
            dry_run,
        } => Request::Compose {
            project,
            edit: agent_video_workbench::json::read(&request)?,
            expected_revision,
            key,
            dry_run,
        },
        Action::PlanEdit {
            project,
            request,
            expected_revision,
        } => Request::PlanEdit {
            project,
            plan: agent_video_workbench::json::read(&request)?,
            expected_revision,
        },
        Action::ApplyEditPlan {
            project,
            request,
            expected_revision,
            key,
            plan_sha256,
            dry_run,
        } => Request::ApplyEditPlan {
            project,
            plan: agent_video_workbench::json::read(&request)?,
            expected_revision,
            key,
            plan_sha256,
            dry_run,
        },
        Action::TranscriptImport {
            project,
            request,
            expected_revision,
            key,
        } => Request::TranscriptImport {
            project,
            transcript: agent_video_workbench::json::read(&request)?,
            expected_revision,
            key,
        },
        other => serde_json::from_value(serde_json::to_value(other)?)?,
    };
    service.execute(request)
}

fn main() {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) if e.use_stderr() => {
            println!(
                "{}",
                json!({"ok":false,"apiVersion":"1","error":{"code":"E_ARGUMENT","message":e.to_string()}})
            );
            std::process::exit(2);
        }
        Err(e) => {
            print!("{e}");
            return;
        }
    };
    let pointer = cli.result_pointer.clone();
    if pointer.as_ref().is_some_and(|p| {
        (!p.is_empty() && !p.starts_with('/'))
            || p.split('~')
                .skip(1)
                .any(|escape| !escape.starts_with(['0', '1']))
            || matches!(cli.command, Action::Mcp { .. })
    }) {
        println!(
            "{}",
            json!({"ok":false,"apiVersion":"1","error":{"code":"E_ARGUMENT","message":"--result-pointer requires a JSON Pointer (empty or beginning with /) and is unavailable for MCP stdio"}})
        );
        std::process::exit(2);
    }
    if let Action::Mcp { root } = &cli.command {
        let result = (|| {
            std::fs::create_dir_all(root)?;
            let asr = asr_config(&cli)?;
            let service = Service {
                root: Some(root.canonicalize()?),
                backend: agent_video_workbench::media::backend(
                    cli.ffmpeg.clone(),
                    cli.ffprobe.clone(),
                ),
                executable: std::env::current_exe()?,
                asr,
                provider: provider_config(&cli)?,
                downloads: agent_video_workbench::transfer::Policy {
                    hosts: cli.download_host.clone(),
                    allow_loopback_http: cli.download_loopback_http,
                },
            };
            agent_video_workbench::mcp::serve(
                &service,
                &mut std::io::stdin().lock(),
                &mut std::io::stdout().lock(),
            )
        })();
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    let result = agent_video_workbench::service::envelope(execute(cli));
    if result["ok"] == true
        && let Some(pointer) = pointer
    {
        match result["result"].pointer(&pointer) {
            Some(Value::String(value)) => println!("{value}"),
            Some(value) => println!("{value}"),
            None => {
                println!(
                    "{}",
                    json!({"ok":false,"apiVersion":"1","error":{"code":"E_RESULT_POINTER","message":"Operation succeeded but result field is absent; do not retry a mutation with a new key","pointer":pointer},"result":result["result"]})
                );
                std::process::exit(1);
            }
        }
    } else {
        println!("{result}");
    }
    if result["ok"] == false {
        std::process::exit(1);
    }
}

fn asr_config(cli: &Cli) -> Result<Option<agent_video_workbench::asr::Config>> {
    let Some(program) = &cli.whisper else {
        return Ok(None);
    };
    let model = cli
        .whisper_model
        .as_ref()
        .ok_or_else(|| agent_video_workbench::Error::Invalid("ASR model path missing".into()))?;
    let hash = cli
        .whisper_model_sha256
        .clone()
        .ok_or_else(|| agent_video_workbench::Error::Invalid("ASR model hash missing".into()))?;
    Ok(Some(agent_video_workbench::asr::Config {
        program: program.canonicalize()?,
        program_sha256: agent_video_workbench::media::hash_file(program)?,
        model: model.canonicalize()?,
        model_sha256: hash,
        language: cli.whisper_language.clone(),
    }))
}

fn provider_config(cli: &Cli) -> Result<Option<agent_video_workbench::analysis::Provider>> {
    cli.analysis_provider
        .as_ref()
        .map(|p| {
            Ok(agent_video_workbench::analysis::Provider {
                program: p.canonicalize()?,
                sha256: agent_video_workbench::media::hash_file(p)?,
            })
        })
        .transpose()
}

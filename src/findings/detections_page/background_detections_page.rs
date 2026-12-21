use std::{collections::HashMap, fs, path::PathBuf, rc::Rc};

use futures::{Stream, StreamExt, stream};
use jiff::Timestamp;
use protection_status_proxy::OpenDetection;
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller,
    abstractions::Toaster, actions::ActionName, adw, adw::prelude::*, gtk,
    prelude::FactoryVecDeque,
};
use tokio::task::spawn_blocking;

use crate::{
    application_window::{
        application_actions::{ONLINE_SERVICES_ACTION_NAME, PreferencesAction},
        protection_evidence_refresh::{EvidenceRefresh, EvidenceUpdate, GatheredEvidence},
        sidebar_area_status::{AreaSummary, detections_summary},
    },
    findings::detections_page::{
        alert_delivery_presentation::{AlertReadiness, AlertStepAction, alert_group_steps},
        detected_file_state::{DetectedFileState, FileOwner, OpeningCheck, inspect_detected_file},
        detection_alerts::{
            DetectionAlert, JournalReplay, JournalResume, plan_detection_alerts,
            send_detection_alerts, withdraw_detection_alert,
        },
        detection_list_row::{DetectionListRow, DetectionListRowInit, DetectionListRowOutput},
        detections_view_state::{
            IncidentRequest, IncidentView, JournalBatch, detections_needing_attention_first,
            file_state_for_detection, file_states_to_keep, open_detections, split_journal_batch,
            unresolved_detection_count,
        },
        incident_timeline_presentation::{
            DeletionPrompt, DisplayedDetection, IncidentStep, IncidentStepAction,
            SignatureLookupState, displayed_file_name, incident_timeline,
        },
    },
    host_services::{
        activity_history::{
            activity_history_database::{ActivityHistory, ActivityHistoryFailure},
            user_trust_store::UserTrustList,
        },
        clamav_programs::distribution_install_guides::{
            DistributionFamily, detect_distribution_family,
        },
        clamav_scanner::scanner_output_parser::ThreatIdentity,
        desktop::{flatpak_sandbox::SandboxKind, locale_formatting::MomentFormatters},
        detection_journal::{
            detection_history_store::ResolutionKind,
            detection_journal_follower::{JournalAccess, detection_journal_events},
            detection_journal_records::JournalDetectionRecord,
        },
        protection_evidence::host_protection_evidence::detection_notifications_are_enabled,
        quarantine_vault::{
            quarantine_entry_database::QuarantineVault,
            quarantine_file_moves::QuarantineMoveFailure,
        },
        threat_intel::{
            malware_bazaar_client::look_up_signature,
            service_access::{
                KnownServiceAccess, OnlineServiceAccess, ServiceAccess, read_online_service_access,
            },
        },
    },
    shared_widgets::{
        component_streams::{RunningStream, run_stream},
        database_migration_failure_text::describe_history_failure,
        detected_file::detected_file_facts_group::{
            DetectedFileFactsGroup, DetectedFileFactsGroupInit, DetectedFileFactsGroupInput,
            FileFactsGroupState, ShownDetectedFile,
        },
        journal_follow_failure_text::journal_follow_failure_text,
        loading_indicators::{BUSY_PAGE_NAME, FirstLoad, IDLE_PAGE_NAME, busy_page_name},
        page_widget_templates::ClampedPage,
        plain_toast::plain_text_toast,
        quarantine_failure_text::describe_quarantine_failure,
        step_timeline::{
            copied_command::copy_command_to_clipboard,
            timeline_step_contents::TimelineStepRowOutput,
            timeline_step_row::{
                TimelineStepRow, TimelineStepRowInit, TimelineStepRowInput, show_timeline_steps,
            },
        },
    },
    translated_messages,
    translated_messages::MessageCatalog,
};

const JOURNAL_BATCH_SIZE: usize = 256;
const LIST_VIEW_NAME: &str = "list";
const INCIDENT_VIEW_NAME: &str = "incident";

pub struct BackgroundDetectionsPage {
    pub message_catalog: Rc<MessageCatalog>,
    moment_formatters: Rc<MomentFormatters>,
    activity_history: ActivityHistory,
    quarantine_vault: QuarantineVault,
    distribution_family: DistributionFamily,
    displayed_detections: Vec<DisplayedDetection>,
    journal_access: JournalAccess,
    incident_view: IncidentView,
    application_started: Timestamp,
    first_load: FirstLoad,
    detection_list_rows: FactoryVecDeque<DetectionListRow>,
    incident_file_group: Controller<DetectedFileFactsGroup>,
    incident_rows: FactoryVecDeque<TimelineStepRow<IncidentStepAction>>,
    alert_rows: FactoryVecDeque<TimelineStepRow<AlertStepAction>>,
    evidence_refresh: EvidenceRefresh,
    gathered_evidence: GatheredEvidence,
    service_access: KnownServiceAccess,
    toaster: Toaster,
    _journal_follow: RunningStream,
}

pub struct BackgroundDetectionsPageInit {
    pub message_catalog: Rc<MessageCatalog>,
    pub moment_formatters: Rc<MomentFormatters>,
    pub sandbox_kind: SandboxKind,
    pub activity_history: ActivityHistory,
    pub quarantine_vault: QuarantineVault,
}

#[derive(Debug)]
pub enum BackgroundDetectionsPageInput {
    ReloadRequested,
    IncidentOpened(i64),
    IncidentRequestedForFile(PathBuf),
    BackToListRequested,
    StepRequested(TimelineStepRowOutput<IncidentStepAction>),
    AlertsRefreshRequested,
    EvidenceRefreshChanged(EvidenceRefresh),
    EvidenceGathered(GatheredEvidence),
    AlertStepRequested(TimelineStepRowOutput<AlertStepAction>),
}

impl From<EvidenceUpdate> for BackgroundDetectionsPageInput {
    fn from(evidence_update: EvidenceUpdate) -> Self {
        match evidence_update {
            EvidenceUpdate::RefreshChanged(evidence_refresh) => {
                Self::EvidenceRefreshChanged(evidence_refresh)
            }
            EvidenceUpdate::Gathered(gathered_evidence) => {
                Self::EvidenceGathered(gathered_evidence)
            }
        }
    }
}

#[derive(Debug)]
pub enum BackgroundDetectionsPageOutput {
    UnresolvedCountChanged(usize),
    OpenDetectionsChanged(Vec<OpenDetection>),
    QuarantineReloadNeeded,
    AreaSummaryChanged(AreaSummary),
    EvidenceRefreshRequested,
    SubmissionRequestedForFile(PathBuf),
}

#[derive(Debug)]
pub enum BackgroundDetectionsPageCommand {
    DetectionsRecorded {
        newly_opened: Vec<JournalDetectionRecord>,
        journal_replay: JournalReplay,
    },
    JournalAccessChanged(JournalAccess),
    JournalCursorUnreadable(ActivityHistoryFailure),
    DetectionsLoaded {
        displayed_detections: Vec<DisplayedDetection>,
        incident_request: IncidentRequest,
    },
    LoadingFailed(ActivityHistoryFailure),
    IncidentActionFinished {
        file_path: PathBuf,
        action_outcome: Result<IncidentActionEffect, IncidentActionFailure>,
    },
    SignatureLookupFinished {
        detection_id: i64,
        service_access: OnlineServiceAccess,
        lookup_state: SignatureLookupState,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IncidentActionEffect {
    QuarantineChanged,
    OnlyHistoryChanged,
}

#[derive(Debug, thiserror::Error)]
pub enum IncidentActionFailure {
    #[error("the file belongs to another user")]
    FileOwnedByOtherUser,
    #[error("the file could not be checked")]
    FileNotCheckable,
    #[error("the file could not be removed: {0}")]
    RemovalFailed(#[from] std::io::Error),
    #[error("the file check stopped unexpectedly: {0}")]
    FileCheckInterrupted(#[from] tokio::task::JoinError),
    #[error("the file could not be quarantined: {0}")]
    QuarantineFailed(#[from] QuarantineMoveFailure),
    #[error("the decision could not be saved: {0}")]
    HistoryNotUpdated(#[from] ActivityHistoryFailure),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ResolvingIncidentAction {
    QuarantineFile,
    DeleteFile,
    KeepFile,
}

impl ResolvingIncidentAction {
    const fn resolution_kind(self) -> ResolutionKind {
        match self {
            Self::QuarantineFile => ResolutionKind::MovedToQuarantine,
            Self::DeleteFile => ResolutionKind::DeletedByUser,
            Self::KeepFile => ResolutionKind::DismissedByUser,
        }
    }

    const fn action_effect(self) -> IncidentActionEffect {
        match self {
            Self::QuarantineFile => IncidentActionEffect::QuarantineChanged,
            Self::DeleteFile | Self::KeepFile => IncidentActionEffect::OnlyHistoryChanged,
        }
    }
}

fn describe_incident_action_failure(
    message_catalog: &MessageCatalog,
    action_failure: &IncidentActionFailure,
) -> String {
    match action_failure {
        IncidentActionFailure::FileOwnedByOtherUser => {
            translated_messages::findings::file_owned_other_user(message_catalog)
        }
        IncidentActionFailure::FileNotCheckable => {
            translated_messages::findings::file_not_checkable(message_catalog)
        }
        IncidentActionFailure::RemovalFailed(removal_failure) => {
            translated_messages::findings::removal_failed(message_catalog, removal_failure)
        }
        IncidentActionFailure::FileCheckInterrupted(_) => {
            translated_messages::findings::file_check_interrupted(message_catalog)
        }
        IncidentActionFailure::QuarantineFailed(move_failure) => {
            describe_quarantine_failure(message_catalog, move_failure)
        }
        IncidentActionFailure::HistoryNotUpdated(history_failure) => {
            translated_messages::findings::history_not_updated(
                message_catalog,
                describe_history_failure(message_catalog, history_failure),
            )
        }
    }
}

fn records_not_ignored_by_user(
    user_trust: &UserTrustList,
    detection_records: Vec<JournalDetectionRecord>,
) -> Vec<JournalDetectionRecord> {
    detection_records
        .into_iter()
        .filter(|detection_record| !user_trust.ignores_signature(&detection_record.signature_name))
        .collect()
}

async fn recorded_detection_commands(
    activity_history: &ActivityHistory,
    detection_records: &[JournalDetectionRecord],
    last_cursor: &str,
    journal_replay: JournalReplay,
) -> BackgroundDetectionsPageCommand {
    match activity_history
        .record_detection_batch(detection_records, last_cursor)
        .await
    {
        Ok(newly_opened) => BackgroundDetectionsPageCommand::DetectionsRecorded {
            newly_opened,
            journal_replay,
        },
        Err(recording_failure) => BackgroundDetectionsPageCommand::LoadingFailed(recording_failure),
    }
}

async fn trust_filtered_commands(
    activity_history: &ActivityHistory,
    journal_batch: JournalBatch,
    journal_replay: JournalReplay,
) -> Vec<BackgroundDetectionsPageCommand> {
    match activity_history.load_user_trust().await {
        Ok(user_trust) => {
            let untrusted_records =
                records_not_ignored_by_user(&user_trust, journal_batch.detection_records);
            vec![
                recorded_detection_commands(
                    activity_history,
                    &untrusted_records,
                    &journal_batch.last_cursor,
                    journal_replay,
                )
                .await,
            ]
        }
        Err(trust_failure) => vec![
            BackgroundDetectionsPageCommand::LoadingFailed(trust_failure),
            recorded_detection_commands(
                activity_history,
                &journal_batch.detection_records,
                &journal_batch.last_cursor,
                journal_replay,
            )
            .await,
        ],
    }
}

async fn recorded_batch_commands(
    activity_history: ActivityHistory,
    journal_batch: JournalBatch,
    journal_replay: JournalReplay,
) -> Vec<BackgroundDetectionsPageCommand> {
    let access_commands = journal_batch
        .access_changes
        .iter()
        .cloned()
        .map(BackgroundDetectionsPageCommand::JournalAccessChanged)
        .collect::<Vec<_>>();
    let recording_commands = if journal_batch.detection_records.is_empty() {
        Vec::new()
    } else {
        trust_filtered_commands(&activity_history, journal_batch, journal_replay).await
    };
    access_commands
        .into_iter()
        .chain(recording_commands)
        .collect()
}

fn recorded_detection_updates(
    activity_history: ActivityHistory,
) -> impl Stream<Item = BackgroundDetectionsPageCommand> + Send + 'static {
    let start_history = activity_history.clone();
    stream::once(async move {
        JournalResume::from_saved_cursor(start_history.saved_journal_cursor().await)
    })
    .flat_map(move |journal_resume| {
        let recording_history = activity_history.clone();
        let start_position = journal_resume.start_position();
        let journal_replay = journal_resume.journal_replay();
        let cursor_warning = journal_resume
            .into_cursor_failure()
            .map(BackgroundDetectionsPageCommand::JournalCursorUnreadable);
        stream::iter(cursor_warning).chain(
            detection_journal_events(start_position)
                .ready_chunks(JOURNAL_BATCH_SIZE)
                .then(move |journal_events| {
                    recorded_batch_commands(
                        recording_history.clone(),
                        split_journal_batch(journal_events),
                        journal_replay,
                    )
                })
                .flat_map(stream::iter),
        )
    })
}

pub async fn load_displayed_detections(
    activity_history: ActivityHistory,
    known_file_states: HashMap<i64, DetectedFileState>,
) -> Result<Vec<DisplayedDetection>, ActivityHistoryFailure> {
    let stored_detections = activity_history.list_detections().await?;
    let displayed_detections = spawn_blocking(move || {
        stored_detections
            .into_iter()
            .map(|stored_detection| DisplayedDetection {
                file_state: file_state_for_detection(
                    &stored_detection,
                    &known_file_states,
                    inspect_detected_file,
                ),
                stored_detection,
            })
            .collect::<Vec<_>>()
    })
    .await
    .map_err(ActivityHistoryFailure::DetectedFileCheckInterrupted)?;
    Ok(displayed_detections)
}

async fn loaded_detections_command(
    activity_history: ActivityHistory,
    known_file_states: HashMap<i64, DetectedFileState>,
    incident_request: IncidentRequest,
) -> BackgroundDetectionsPageCommand {
    match load_displayed_detections(activity_history, known_file_states).await {
        Ok(displayed_detections) => BackgroundDetectionsPageCommand::DetectionsLoaded {
            displayed_detections,
            incident_request,
        },
        Err(listing_failure) => BackgroundDetectionsPageCommand::LoadingFailed(listing_failure),
    }
}

async fn signature_lookup_state(
    malware_bazaar_access: &ServiceAccess,
    signature_name: &str,
) -> SignatureLookupState {
    let Some(auth_key) = malware_bazaar_access.ready_key() else {
        return SignatureLookupState::NotLookedUp;
    };
    match look_up_signature(auth_key.as_str(), signature_name).await {
        Ok(signature_lookup) => SignatureLookupState::LookupFinished(signature_lookup),
        Err(lookup_failure) => SignatureLookupState::BazaarLookupFailed(lookup_failure),
    }
}

async fn file_state_of_own_file(
    file_path: PathBuf,
) -> Result<DetectedFileState, IncidentActionFailure> {
    let file_state = spawn_blocking(move || {
        inspect_detected_file(&file_path, OpeningCheck::InspectWithoutOpening)
    })
    .await?;
    match file_state {
        DetectedFileState::Present {
            owner: FileOwner::OtherUser,
            ..
        } => Err(IncidentActionFailure::FileOwnedByOtherUser),
        DetectedFileState::StateUnknown => Err(IncidentActionFailure::FileNotCheckable),
        DetectedFileState::Present {
            owner: FileOwner::CurrentUser,
            ..
        }
        | DetectedFileState::NoLongerThere => Ok(file_state),
    }
}

async fn delete_detected_file(file_path: PathBuf) -> Result<(), IncidentActionFailure> {
    if file_state_of_own_file(file_path.clone()).await? == DetectedFileState::NoLongerThere {
        return Ok(());
    }
    spawn_blocking(move || fs::remove_file(&file_path)).await??;
    Ok(())
}

impl BackgroundDetectionsPage {
    fn start_reload(&self, sender: &ComponentSender<Self>, incident_request: IncidentRequest) {
        let activity_history = self.activity_history.clone();
        sender.oneshot_command(loaded_detections_command(
            activity_history,
            HashMap::new(),
            incident_request,
        ));
    }

    fn refresh_after_sightings(
        &self,
        newly_opened: &[JournalDetectionRecord],
        sender: &ComponentSender<Self>,
    ) {
        let activity_history = self.activity_history.clone();
        let known_file_states = file_states_to_keep(&self.displayed_detections, newly_opened);
        sender.oneshot_command(loaded_detections_command(
            activity_history,
            known_file_states,
            IncidentRequest::KeepShownIncident,
        ));
    }

    const fn shown_view_name(&self) -> &'static str {
        match self.incident_view {
            IncidentView::DetectionList => LIST_VIEW_NAME,
            IncidentView::IncidentOpen { .. } => INCIDENT_VIEW_NAME,
        }
    }

    fn opened_file_name(&self) -> String {
        self.opened_detection()
            .map_or_else(String::new, |displayed_detection| {
                displayed_file_name(&displayed_detection.stored_detection)
            })
    }

    fn opened_detection(&self) -> Option<&DisplayedDetection> {
        let detection_id = self.incident_view.opened_detection_id()?;
        self.displayed_detections
            .iter()
            .find(|displayed_detection| {
                displayed_detection.stored_detection.detection_id == detection_id
            })
    }

    fn list_description(&self) -> String {
        let message_catalog = Rc::clone(&self.message_catalog);
        match &self.journal_access {
            JournalAccess::JournalUnreadable => {
                translated_messages::findings::journal_unreadable_list(&message_catalog)
            }
            JournalAccess::FollowingFailed(follow_failure) => {
                journal_follow_failure_text(&message_catalog, follow_failure)
            }
            JournalAccess::FollowingJournal if self.first_load == FirstLoad::StillLoading => {
                translated_messages::findings::loading_detections(&message_catalog)
            }
            JournalAccess::FollowingJournal if self.displayed_detections.is_empty() => {
                translated_messages::findings::nothing_detected_background(&message_catalog)
            }
            JournalAccess::FollowingJournal => {
                translated_messages::findings::access_scanning_scheduled_scans(&message_catalog)
            }
        }
    }

    fn show_detection_list(&mut self) {
        let message_catalog = Rc::clone(&self.message_catalog);
        let mut row_guard = self.detection_list_rows.guard();
        row_guard.clear();
        detections_needing_attention_first(&self.displayed_detections)
            .into_iter()
            .for_each(|displayed_detection| {
                row_guard.push_back(DetectionListRowInit {
                    displayed_detection,
                    message_catalog: Rc::clone(&message_catalog),
                });
            });
    }

    fn show_alert_steps(&mut self) {
        let message_catalog = Rc::clone(&self.message_catalog);
        let GatheredEvidence::Gathered {
            protection_evidence,
            ..
        } = &self.gathered_evidence
        else {
            return;
        };
        show_timeline_steps(
            &message_catalog,
            &mut self.alert_rows,
            alert_group_steps(
                &message_catalog,
                protection_evidence,
                &AlertReadiness {
                    journal_access: self.journal_access.clone(),
                    notifications_enabled: detection_notifications_are_enabled(),
                },
                self.distribution_family,
            ),
        );
    }

    fn report_area_summary(&self, sender: &ComponentSender<Self>) {
        let message_catalog = Rc::clone(&self.message_catalog);
        let GatheredEvidence::Gathered {
            protection_evidence,
            ..
        } = &self.gathered_evidence
        else {
            return;
        };
        let _shell_closed = sender.output(BackgroundDetectionsPageOutput::AreaSummaryChanged(
            detections_summary(
                &message_catalog,
                protection_evidence,
                unresolved_detection_count(&self.displayed_detections),
                &AlertReadiness {
                    journal_access: self.journal_access.clone(),
                    notifications_enabled: detection_notifications_are_enabled(),
                },
            ),
        ));
    }

    fn run_alert_action(chosen_action: AlertStepAction, root: &adw::ToastOverlay) {
        match chosen_action {
            AlertStepAction::OpenPreferences => {
                let _action_missing = root.activate_action(&PreferencesAction::action_name(), None);
            }
        }
    }

    fn opened_incident_steps(&self) -> Vec<IncidentStep> {
        let message_catalog = Rc::clone(&self.message_catalog);
        let moment_formatters = Rc::clone(&self.moment_formatters);
        let IncidentView::IncidentOpen {
            deletion_prompt,
            signature_lookup,
            ..
        } = &self.incident_view
        else {
            return Vec::new();
        };
        self.opened_detection()
            .map(|displayed_detection| {
                incident_timeline(
                    &message_catalog,
                    &moment_formatters,
                    displayed_detection,
                    *deletion_prompt,
                    signature_lookup,
                    &self.service_access,
                    self.distribution_family,
                )
            })
            .unwrap_or_default()
    }

    fn show_incident_view(&mut self) {
        if let Some(displayed_detection) = self.opened_detection() {
            self.incident_file_group
                .emit(DetectedFileFactsGroupInput::FileShown(ShownDetectedFile {
                    file_path: displayed_detection.stored_detection.file_path.clone(),
                    facts_source: displayed_detection.file_state.facts_source(),
                }));
        }
        let incident_steps = self.opened_incident_steps();
        if self.incident_rows.len() == incident_steps.len() {
            (0..)
                .zip(incident_steps)
                .for_each(|(row_position, timeline_step)| {
                    self.incident_rows.send(
                        row_position,
                        TimelineStepRowInput::StepChanged(Box::new(timeline_step)),
                    );
                });
        } else {
            let mut row_guard = self.incident_rows.guard();
            row_guard.clear();
            incident_steps.into_iter().for_each(|timeline_step| {
                row_guard.push_back(TimelineStepRowInit {
                    timeline_step,
                    message_catalog: Rc::clone(&self.message_catalog),
                });
            });
        }
    }

    fn taken_incident_view(&mut self) -> IncidentView {
        std::mem::take(&mut self.incident_view)
    }

    fn replace_incident_view(&mut self, next_view: IncidentView) {
        self.incident_view = next_view.still_listed_in(&self.displayed_detections);
        self.show_incident_view();
    }

    fn resolve_in_background(
        &self,
        sender: &ComponentSender<Self>,
        displayed_detection: &DisplayedDetection,
        resolving_action: ResolvingIncidentAction,
    ) {
        let activity_history = self.activity_history.clone();
        let quarantine_vault = self.quarantine_vault.clone();
        let stored_detection = displayed_detection.stored_detection.clone();
        sender.oneshot_command(async move {
            let action_outcome = async {
                match resolving_action {
                    ResolvingIncidentAction::QuarantineFile => {
                        file_state_of_own_file(stored_detection.file_path.clone()).await?;
                        quarantine_vault
                            .move_file_into_quarantine(
                                &stored_detection.file_path,
                                &ThreatIdentity::Signature {
                                    signature_name: stored_detection.signature_name.clone(),
                                },
                            )
                            .await?;
                    }
                    ResolvingIncidentAction::DeleteFile => {
                        delete_detected_file(stored_detection.file_path.clone()).await?;
                    }
                    ResolvingIncidentAction::KeepFile => {}
                }
                activity_history
                    .resolve_detection(
                        stored_detection.detection_id,
                        resolving_action.resolution_kind(),
                        Timestamp::now(),
                    )
                    .await?;
                Ok(resolving_action.action_effect())
            }
            .await;
            BackgroundDetectionsPageCommand::IncidentActionFinished {
                file_path: stored_detection.file_path,
                action_outcome,
            }
        });
    }

    fn resolve_opened_incident(
        &mut self,
        sender: &ComponentSender<Self>,
        resolving_action: ResolvingIncidentAction,
    ) {
        let next_view = self
            .taken_incident_view()
            .with_deletion_prompt(DeletionPrompt::NotAsked);
        self.replace_incident_view(next_view);
        if let Some(displayed_detection) = self.opened_detection().cloned() {
            self.resolve_in_background(sender, &displayed_detection, resolving_action);
        }
    }

    fn start_signature_lookup(&mut self, sender: &ComponentSender<Self>) {
        let Some(stored_detection) = self
            .opened_detection()
            .map(|displayed_detection| displayed_detection.stored_detection.clone())
        else {
            return;
        };
        let detection_id = stored_detection.detection_id;
        let next_view = self
            .taken_incident_view()
            .with_signature_lookup(detection_id, SignatureLookupState::LookingUp);
        self.replace_incident_view(next_view);
        sender.oneshot_command(async move {
            let service_access = read_online_service_access().await;
            BackgroundDetectionsPageCommand::SignatureLookupFinished {
                detection_id,
                lookup_state: signature_lookup_state(
                    &service_access.malware_bazaar_access,
                    &stored_detection.signature_name,
                )
                .await,
                service_access,
            }
        });
    }

    fn run_incident_action(
        &mut self,
        chosen_action: IncidentStepAction,
        sender: &ComponentSender<Self>,
    ) {
        match chosen_action {
            IncidentStepAction::LookUpIncidentSignature => self.start_signature_lookup(sender),
            IncidentStepAction::OpenOnlineServices => {
                relm4::main_application().activate_action(ONLINE_SERVICES_ACTION_NAME, None);
            }
            IncidentStepAction::AskIncidentDeletion => {
                let next_view = self
                    .taken_incident_view()
                    .with_deletion_prompt(DeletionPrompt::AwaitingAnswer);
                self.replace_incident_view(next_view);
            }
            IncidentStepAction::CancelIncidentDeletion => {
                let next_view = self
                    .taken_incident_view()
                    .with_deletion_prompt(DeletionPrompt::NotAsked);
                self.replace_incident_view(next_view);
            }
            IncidentStepAction::QuarantineIncident => {
                self.resolve_opened_incident(sender, ResolvingIncidentAction::QuarantineFile);
            }
            IncidentStepAction::DeleteIncidentFile => {
                self.resolve_opened_incident(sender, ResolvingIncidentAction::DeleteFile);
            }
            IncidentStepAction::DismissIncident => {
                self.resolve_opened_incident(sender, ResolvingIncidentAction::KeepFile);
            }
            IncidentStepAction::SubmitIncidentSample => {
                if let Some(displayed_detection) = self.opened_detection() {
                    let _shell_closed =
                        sender.output(BackgroundDetectionsPageOutput::SubmissionRequestedForFile(
                            displayed_detection.stored_detection.file_path.clone(),
                        ));
                }
            }
        }
    }
}

#[relm4::component(pub)]
impl Component for BackgroundDetectionsPage {
    type Init = BackgroundDetectionsPageInit;
    type Input = BackgroundDetectionsPageInput;
    type Output = BackgroundDetectionsPageOutput;
    type CommandOutput = BackgroundDetectionsPageCommand;

    view! {
        adw::ToastOverlay {
            connect_map => BackgroundDetectionsPageInput::ReloadRequested,

            #[wrap(Some)]
            set_child = &adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {
                    #[wrap(Some)]
                    set_title_widget = &adw::WindowTitle {
                        set_title: &translated_messages::findings::detections_title(&model.message_catalog),
                        #[watch]
                        set_subtitle: &model.opened_file_name(),
                    },

                    pack_start = &gtk::Button {
                        set_icon_name: "go-previous-symbolic",
                        set_tooltip_text: Some(&translated_messages::findings::back_detections_tooltip(&model.message_catalog)),
                        #[watch]
                        set_visible: model.opened_detection().is_some(),
                        connect_clicked => BackgroundDetectionsPageInput::BackToListRequested,
                    },
                },

                #[wrap(Some)]
                set_content = &gtk::Stack {
                    set_transition_type: gtk::StackTransitionType::Crossfade,

                    add_named[Some(LIST_VIEW_NAME)] = &adw::PreferencesPage {
                        set_title: &translated_messages::findings::detections_title(&model.message_catalog),

                        #[local_ref]
                        add = detection_list_group -> adw::PreferencesGroup {
                            set_title: &translated_messages::findings::detections_title(&model.message_catalog),
                            #[watch]
                            set_description: Some(&gtk::glib::markup_escape_text(&model.list_description())),
                            #[wrap(Some)]
                            set_header_suffix = &adw::Spinner {
                                set_halign: gtk::Align::Center,
                                set_valign: gtk::Align::Center,
                                #[watch]
                                set_visible: model.first_load == FirstLoad::StillLoading,
                            },
                        },

                        #[local_ref]
                        add = alert_group -> adw::PreferencesGroup {
                            set_title: &translated_messages::findings::alerts_title(&model.message_catalog),
                            set_description: Some(&translated_messages::findings::detections_reach_keeps_description(&model.message_catalog)),
                            #[wrap(Some)]
                            set_header_suffix = &gtk::Stack {
                                add_named[Some(IDLE_PAGE_NAME)] = &gtk::Button {
                                    set_icon_name: "view-refresh-symbolic",
                                    set_tooltip_text: Some(&translated_messages::findings::check_again_background_tooltip(&model.message_catalog)),
                                    set_valign: gtk::Align::Center,
                                    add_css_class: "flat",
                                    connect_clicked => BackgroundDetectionsPageInput::AlertsRefreshRequested,
                                },
                                add_named[Some(BUSY_PAGE_NAME)] = &adw::Spinner {
                                    set_halign: gtk::Align::Center,
                                    set_valign: gtk::Align::Center,
                                    set_tooltip_text: Some(&translated_messages::findings::checking_background_tooltip(&model.message_catalog)),
                                },
                                #[watch]
                                set_visible_child_name: busy_page_name(model.evidence_refresh.is_running()),
                            },
                        },
                    },

                    #[template]
                    add_named[Some(INCIDENT_VIEW_NAME)] = &ClampedPage {
                        #[template_child]
                        page_content {
                            #[local_ref]
                            incident_file_group -> gtk::Box {},

                            #[local_ref]
                            incident_group -> adw::PreferencesGroup {},
                        },
                    },

                    #[watch]
                    set_visible_child_name: model.shown_view_name(),
                },
            },
        }
    }

    fn init(
        page_init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let message_catalog = page_init.message_catalog;
        let moment_formatters = page_init.moment_formatters;
        let sandbox_kind = page_init.sandbox_kind;
        let model = Self {
            incident_file_group: DetectedFileFactsGroup::builder()
                .launch(DetectedFileFactsGroupInit {
                    message_catalog: Rc::clone(&message_catalog),
                    moment_formatters: Rc::clone(&moment_formatters),
                    group_state: FileFactsGroupState::NothingShown,
                })
                .detach(),
            message_catalog,
            moment_formatters,
            activity_history: page_init.activity_history.clone(),
            quarantine_vault: page_init.quarantine_vault,
            distribution_family: detect_distribution_family(sandbox_kind),
            displayed_detections: Vec::new(),
            journal_access: JournalAccess::FollowingJournal,
            incident_view: IncidentView::DetectionList,
            application_started: Timestamp::now(),
            first_load: FirstLoad::StillLoading,
            detection_list_rows: FactoryVecDeque::builder()
                .launch(adw::PreferencesGroup::default())
                .forward(sender.input_sender(), |row_output| match row_output {
                    DetectionListRowOutput::IncidentOpened(detection_id) => {
                        BackgroundDetectionsPageInput::IncidentOpened(detection_id)
                    }
                }),
            incident_rows: FactoryVecDeque::builder()
                .launch(adw::PreferencesGroup::default())
                .forward(
                    sender.input_sender(),
                    BackgroundDetectionsPageInput::StepRequested,
                ),
            alert_rows: FactoryVecDeque::builder()
                .launch(adw::PreferencesGroup::default())
                .forward(
                    sender.input_sender(),
                    BackgroundDetectionsPageInput::AlertStepRequested,
                ),
            evidence_refresh: EvidenceRefresh::NothingRunning,
            gathered_evidence: GatheredEvidence::NotGatheredYet,
            service_access: KnownServiceAccess::AccessNotReadYet,
            toaster: Toaster::new(&root),
            _journal_follow: run_stream(
                &sender,
                recorded_detection_updates(page_init.activity_history),
            ),
        };
        let detection_list_group = model.detection_list_rows.widget();
        let incident_file_group = model.incident_file_group.widget();
        let incident_group = model.incident_rows.widget();
        let alert_group = model.alert_rows.widget();
        let widgets = view_output!();
        model.start_reload(&sender, IncidentRequest::KeepShownIncident);
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        page_input: BackgroundDetectionsPageInput,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        match page_input {
            BackgroundDetectionsPageInput::ReloadRequested => {
                self.start_reload(&sender, IncidentRequest::KeepShownIncident);
            }
            BackgroundDetectionsPageInput::IncidentOpened(detection_id) => {
                self.replace_incident_view(IncidentView::freshly_opened(detection_id));
            }
            BackgroundDetectionsPageInput::IncidentRequestedForFile(file_path) => {
                self.start_reload(&sender, IncidentRequest::OpenIncidentForFile { file_path });
            }
            BackgroundDetectionsPageInput::BackToListRequested => {
                self.replace_incident_view(IncidentView::DetectionList);
            }
            BackgroundDetectionsPageInput::StepRequested(TimelineStepRowOutput::CopyRequested(
                copied_text,
            )) => {
                root.clipboard().set_text(&copied_text);
                self.toaster
                    .toast(&translated_messages::findings::copied_clipboard_toast(
                        &message_catalog,
                    ));
            }
            BackgroundDetectionsPageInput::StepRequested(TimelineStepRowOutput::ActionChosen(
                chosen_action,
            )) => self.run_incident_action(chosen_action, &sender),
            BackgroundDetectionsPageInput::AlertsRefreshRequested => {
                let _shell_closed =
                    sender.output(BackgroundDetectionsPageOutput::EvidenceRefreshRequested);
            }
            BackgroundDetectionsPageInput::EvidenceRefreshChanged(evidence_refresh) => {
                self.evidence_refresh = evidence_refresh;
            }
            BackgroundDetectionsPageInput::EvidenceGathered(gathered_evidence) => {
                if let GatheredEvidence::Gathered {
                    protection_evidence,
                    ..
                } = &gathered_evidence
                {
                    let gathered_access = KnownServiceAccess::AccessRead(
                        protection_evidence.online_service_access.clone(),
                    );
                    if gathered_access != self.service_access {
                        self.service_access = gathered_access;
                        self.show_incident_view();
                    }
                }
                self.gathered_evidence = gathered_evidence;
                self.show_alert_steps();
                self.report_area_summary(&sender);
            }
            BackgroundDetectionsPageInput::AlertStepRequested(
                TimelineStepRowOutput::ActionChosen(chosen_action),
            ) => Self::run_alert_action(chosen_action, root),
            BackgroundDetectionsPageInput::AlertStepRequested(
                TimelineStepRowOutput::CopyRequested(copied_command),
            ) => {
                copy_command_to_clipboard(root, &self.toaster, &message_catalog, &copied_command);
            }
        }
    }

    fn update_cmd(
        &mut self,
        page_command: BackgroundDetectionsPageCommand,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        match page_command {
            BackgroundDetectionsPageCommand::DetectionsRecorded {
                newly_opened,
                journal_replay,
            } => {
                send_detection_alerts(
                    &message_catalog,
                    &plan_detection_alerts(&newly_opened, journal_replay, self.application_started),
                );
                self.refresh_after_sightings(&newly_opened, &sender);
            }
            BackgroundDetectionsPageCommand::JournalAccessChanged(journal_access) => {
                self.journal_access = journal_access;
                self.show_alert_steps();
                self.report_area_summary(&sender);
            }
            BackgroundDetectionsPageCommand::JournalCursorUnreadable(cursor_failure) => {
                send_detection_alerts(
                    &message_catalog,
                    &[DetectionAlert::MissedDetectionsUncountable],
                );
                self.toaster.add_toast(plain_text_toast(
                    &translated_messages::findings::detections_lazaret_stopped(
                        &message_catalog,
                        describe_history_failure(&message_catalog, &cursor_failure),
                    ),
                ));
            }
            BackgroundDetectionsPageCommand::DetectionsLoaded {
                displayed_detections,
                incident_request,
            } => {
                self.first_load = FirstLoad::LoadFinished;
                self.displayed_detections = displayed_detections;
                self.show_detection_list();
                let next_view = self
                    .taken_incident_view()
                    .with_requested_incident(&self.displayed_detections, &incident_request);
                self.replace_incident_view(next_view);
                let _shell_closed =
                    sender.output(BackgroundDetectionsPageOutput::UnresolvedCountChanged(
                        unresolved_detection_count(&self.displayed_detections),
                    ));
                let _shell_closed =
                    sender.output(BackgroundDetectionsPageOutput::OpenDetectionsChanged(
                        open_detections(&self.displayed_detections),
                    ));
                self.report_area_summary(&sender);
            }
            BackgroundDetectionsPageCommand::LoadingFailed(history_failure) => {
                self.toaster.add_toast(plain_text_toast(
                    &translated_messages::findings::detections_not_read_error(
                        &message_catalog,
                        describe_history_failure(&message_catalog, &history_failure),
                    ),
                ));
            }
            BackgroundDetectionsPageCommand::SignatureLookupFinished {
                detection_id,
                service_access,
                lookup_state,
            } => {
                self.service_access = KnownServiceAccess::AccessRead(service_access);
                let next_view = self
                    .taken_incident_view()
                    .with_signature_lookup(detection_id, lookup_state);
                self.replace_incident_view(next_view);
            }
            BackgroundDetectionsPageCommand::IncidentActionFinished {
                file_path,
                action_outcome,
            } => {
                if action_outcome.is_ok() {
                    withdraw_detection_alert(&file_path);
                }
                match action_outcome {
                    Ok(IncidentActionEffect::QuarantineChanged) => {
                        let _shell_closed =
                            sender.output(BackgroundDetectionsPageOutput::QuarantineReloadNeeded);
                    }
                    Ok(IncidentActionEffect::OnlyHistoryChanged) => {}
                    Err(action_failure) => {
                        self.toaster.add_toast(plain_text_toast(
                            &describe_incident_action_failure(&message_catalog, &action_failure),
                        ));
                    }
                }
                self.start_reload(&sender, IncidentRequest::KeepShownIncident);
            }
        }
    }
}

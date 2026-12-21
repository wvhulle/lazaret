use std::{
    mem::discriminant,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller, RelmWidgetExt,
    abstractions::Toaster,
    adw,
    adw::prelude::*,
    gtk,
    gtk::{gdk, gio, glib},
    prelude::{DynamicIndex, FactoryVecDeque},
};
use tempfile::NamedTempFile;

use crate::{
    application_window::{
        application_pages::ApplicationPage, protection_evidence_refresh::EvidenceUpdate,
        scan_slot_arbiter::DeviceScanActivity,
    },
    host_services::{
        activity_history::activity_history_database::{
            ActivityHistory, ActivityHistoryFailure, ScanOrigin,
        },
        clamav_programs::clamav_report_submission::ClamavReportRequest,
        clamav_scanner::{
            scan_progress_estimates::{RefreshThrottle, file_progress_text},
            scan_progress_events::ScanProgressEvent,
            scanner_command_builder::{
                ProgramLookupFailure, ScannerBackend, ScannerProgramPaths, choose_scanner_backend,
            },
            scanner_output_parser::sanitize_scanner_line,
        },
        desktop::{
            failure_journal_log::log_failure_to_journal,
            flatpak_sandbox::SandboxKind,
            locale_formatting::MomentFormatters,
            stored_settings::{application_settings, scanner_backend_preference},
        },
        quarantine_vault::quarantine_entry_database::QuarantineVault,
        systemd_bus::host_systemd_units::SystemBusAccess,
    },
    scans::{
        manual_scan_page::{
            eicar_test_file::{EicarTestFileFailure, written_eicar_test_file},
            exclusions_page::scan_exclusions_page::{
                ScanExclusionsSection, ScanExclusionsSectionInit,
            },
            scan_options_section::{ScanOptionsSection, ScanOptionsSectionInit},
            scan_page_state::{ScanPageState, ScanStartPermission, ScanStartPermit},
            scan_profile_selection::{ProfileChoiceRow, ScanProfileChoice, TargetRowsChange},
            scan_profiles_dialog::{
                profile_display_text::{describe_profile_store_failure, displayed_profile_name},
                profile_manager_dialog::{
                    ProfileManagerDialog, ProfileManagerDialogInit, ProfileManagerDialogOutput,
                },
                scan_profile_store::{
                    ProfileStoreFailure, ScanProfile, ScanProfileStore, expanded_profile_targets,
                    run_blocking_profile_task,
                },
            },
            scan_target_row::{ScanTargetRow, ScanTargetRowInit, ScanTargetRowOutput},
            scanner_program_trust::{ScannerProgramTrust, scanner_program_trust},
        },
        system_scan_section::system_scan_component::{
            SystemScanSection, SystemScanSectionInit, SystemScanSectionInput,
            SystemScanSectionOutput, SystemScanToast,
        },
    },
    shared_widgets::{
        activity_entries::{
            activity_history_filter::ActivityHistoryFilter,
            activity_history_group::{
                ActivityHistoryGroup, ActivityHistoryGroupInit, ActivityHistoryGroupInput,
            },
        },
        awaited_dialogs::{chosen_files_to_open, chosen_folders_to_open, deliver_local_outcome},
        database_migration_failure_text::describe_history_failure,
        scan_runs::{
            found_threat_row::{FoundThreatRow, FoundThreatRowInit},
            scan_outcome_text::scan_target_name,
            scan_progress_view::ScanProgressBar,
            scan_results_section::scan_results_component::{
                ScanResultsSection, ScanResultsSectionInit, ScanResultsSectionInput,
                ScanResultsSectionOutput,
            },
            scan_run_progress::{
                CancelRequest, FinishedScan, ManualScanProgress, PageScanActivity, RunningScan,
                ScanEnding, ScanRunNumber, ScanStreamEnding, TemporaryScanTarget,
            },
            scan_run_start::{
                ScanRunCommands, ScanRunRequest, finished_results_view, finished_scan_activity,
                notify_finished_scan, start_scan_run,
            },
        },
    },
    translated_messages,
    translated_messages::MessageCatalog,
};

enum ProfileManagerView {
    ManagerClosed,
    ManagerOpen {
        _profile_manager: Controller<ProfileManagerDialog>,
    },
}

enum ScannerBackendView {
    DetectingBackend,
    BackendDetected(ScannerBackend),
    BackendUndetermined(ProgramLookupFailure),
}

pub struct ScanPageInit {
    pub message_catalog: Rc<MessageCatalog>,
    pub moment_formatters: Rc<MomentFormatters>,
    pub sandbox_kind: SandboxKind,
    pub quarantine_vault: QuarantineVault,
    pub activity_history: ActivityHistory,
    pub profile_store: ScanProfileStore,
    pub file_list_directory: PathBuf,
    pub system_bus: SystemBusAccess,
}

#[derive(Debug)]
enum ScanPageNotice {
    NoNoticeShown,
    ProfilesUnloadable(ProfileStoreFailure),
    EicarTestFileUnwritable(EicarTestFileFailure),
    ScanNotRecorded(ActivityHistoryFailure),
}

fn describe_page_notice(message_catalog: &MessageCatalog, page_notice: &ScanPageNotice) -> String {
    match page_notice {
        ScanPageNotice::NoNoticeShown => String::new(),
        ScanPageNotice::ProfilesUnloadable(load_failure) => {
            describe_profile_store_failure(message_catalog, load_failure)
        }
        ScanPageNotice::EicarTestFileUnwritable(eicar_failure) => {
            eicar_failure_text(message_catalog, eicar_failure)
        }
        ScanPageNotice::ScanNotRecorded(recording_failure) => {
            translated_messages::scans::not_added_history_error(
                message_catalog,
                describe_history_failure(message_catalog, recording_failure),
            )
        }
    }
}

const PROGRESS_REPORT_INTERVAL: Duration = Duration::from_secs(1);

const fn shows_page_notice(page_notice: &ScanPageNotice) -> bool {
    !matches!(page_notice, ScanPageNotice::NoNoticeShown)
}

pub struct ScanPage {
    pub message_catalog: Rc<MessageCatalog>,
    sandbox_kind: SandboxKind,
    activity_history: ActivityHistory,
    profile_store: ScanProfileStore,
    profile_choice: ScanProfileChoice,
    profile_manager_view: ProfileManagerView,
    profile_list_reloaded: bool,
    file_list_directory: PathBuf,
    scan_page_state: ScanPageState,
    next_scan_run_number: ScanRunNumber,
    found_threat_rows: FactoryVecDeque<FoundThreatRow>,
    scan_results_section: Controller<ScanResultsSection>,
    scan_target_rows: FactoryVecDeque<ScanTargetRow>,
    scanner_backend_view: ScannerBackendView,
    scanner_program_trust: ScannerProgramTrust,
    page_notice: ScanPageNotice,
    scan_options_section: Controller<ScanOptionsSection>,
    device_scan_activity: DeviceScanActivity,
    reported_scan_activity: PageScanActivity,
    reported_scan_progress: ManualScanProgress,
    progress_report_throttle: RefreshThrottle,
    recent_scans_group: Controller<ActivityHistoryGroup>,
    exclusions_section: Controller<ScanExclusionsSection>,
    system_scan_section: Controller<SystemScanSection>,
    toaster: Toaster,
}

#[derive(Debug)]
pub enum ScanPageInput {
    ChooseFilesRequested,
    ChooseFolderRequested,
    ScanTargetsChosen(Vec<PathBuf>),
    ScanTargetsAdded(Vec<PathBuf>),
    QuickScanRequested,
    DeviceScanActivityChanged(DeviceScanActivity),
    ProfileRowSelected { row_position: usize },
    ManageProfilesRequested,
    ProfilesChanged,
    RunProfileRequested(ScanProfile),
    RemoveTargetRequested(DynamicIndex),
    StartScanRequested,
    EicarTestRequested,
    CancelScanRequested,
    NewScanRequested,
    CopyResultsRequested,
    ExportResultsRequested,
    ToastRequested(String),
    SystemScanToastShown(SystemScanToast),
    EvidenceUpdated(EvidenceUpdate),
    EvidenceRefreshRequested,
    QuarantineEntriesChanged,
    ClamavReportConfirmed(ClamavReportRequest),
    HistoryReloadRequested,
}

impl From<EvidenceUpdate> for ScanPageInput {
    fn from(evidence_update: EvidenceUpdate) -> Self {
        Self::EvidenceUpdated(evidence_update)
    }
}

#[derive(Debug)]
pub enum ScanPageOutput {
    ScanActivityChanged(PageScanActivity),
    ScanProgressChanged(ManualScanProgress),
    QuarantineEntriesChanged,
    ActivityRecorded,
    ClamavReportConfirmed(ClamavReportRequest),
    EvidenceRefreshRequested,
}

#[derive(Debug)]
pub enum ScanPageCommand {
    ProgressBatchArrived {
        scan_run_number: ScanRunNumber,
        progress_batch: Vec<ScanProgressEvent>,
    },
    ScanStreamFinished {
        scan_run_number: ScanRunNumber,
    },
    ScannerLookupFailed(ProgramLookupFailure),
    ScannerBackendDetected {
        scanner_backend: ScannerBackend,
        scanner_program_trust: ScannerProgramTrust,
    },
    ActivityRecordingFinished(Result<(), ActivityHistoryFailure>),
    ProfilesLoaded(Result<Vec<ScanProfile>, ProfileStoreFailure>),
    EicarTestFileWritten(Result<NamedTempFile, EicarTestFileFailure>),
}

fn close_enclosing_popover(clicked_button: &gtk::Button) {
    if let Some(enclosing_popover) = clicked_button
        .ancestor(gtk::Popover::static_type())
        .and_downcast::<gtk::Popover>()
    {
        enclosing_popover.popdown();
    }
}

fn profile_choice_label(message_catalog: &MessageCatalog, choice_row: &ProfileChoiceRow) -> String {
    match choice_row {
        ProfileChoiceRow::ManualTargetsRow => {
            translated_messages::scans::no_profile_manual(message_catalog)
        }
        ProfileChoiceRow::StoredProfileRow(stored_profile) => {
            sanitize_scanner_line(&displayed_profile_name(message_catalog, stored_profile))
        }
    }
}

fn dropped_file_paths(dropped_value: &glib::Value) -> Vec<PathBuf> {
    dropped_value
        .get::<gdk::FileList>()
        .map(|dropped_files| {
            dropped_files
                .files()
                .iter()
                .filter_map(gio::prelude::FileExt::path)
                .collect()
        })
        .unwrap_or_default()
}

enum ManualScanStart {
    StartPermitted(ScanStartPermit),
    StartRefused,
}

fn device_scan_running_toast(message_catalog: &MessageCatalog) -> adw::Toast {
    let refusal_toast = adw::Toast::builder()
        .title(translated_messages::scans::removable_drive_scanned_title(
            message_catalog,
        ))
        .use_markup(false)
        .build();
    refusal_toast.set_button_label(Some(
        &translated_messages::scans::open_removable_drives_button(message_catalog),
    ));
    refusal_toast.set_action_name(Some("win.show-page"));
    refusal_toast.set_action_target_value(Some(
        &ApplicationPage::RemovableDrives.page_name().to_variant(),
    ));
    refusal_toast
}

impl ScanPage {
    fn manual_scan_start(&self) -> ManualScanStart {
        let message_catalog = Rc::clone(&self.message_catalog);
        match (
            self.device_scan_activity,
            self.scan_page_state.new_scan_permission(),
        ) {
            (DeviceScanActivity::DeviceScanHoldsSlot, _) => {
                self.toaster
                    .add_toast(device_scan_running_toast(&message_catalog));
                ManualScanStart::StartRefused
            }
            (
                DeviceScanActivity::DeviceScanIdle,
                ScanStartPermission::ScanMayStart(start_permit),
            ) => ManualScanStart::StartPermitted(start_permit),
            (DeviceScanActivity::DeviceScanIdle, ScanStartPermission::ScanAlreadyActive) => {
                ManualScanStart::StartRefused
            }
        }
    }

    fn report_scan_activity(&mut self, sender: &ComponentSender<Self>) {
        let current_activity = if self.scan_page_state.scan_is_active() {
            PageScanActivity::PageScanActive
        } else {
            PageScanActivity::PageScanIdle
        };
        if current_activity != self.reported_scan_activity {
            self.reported_scan_activity = current_activity;
            let _shell_closed =
                sender.output(ScanPageOutput::ScanActivityChanged(current_activity));
        }
        self.report_scan_progress(sender);
    }

    fn report_scan_progress(&mut self, sender: &ComponentSender<Self>) {
        let threat_count = self.found_threat_rows.len() as u64;
        let current_progress = self.scan_page_state.manual_scan_progress(threat_count);
        if current_progress == self.reported_scan_progress {
            return;
        }
        if discriminant(&current_progress) == discriminant(&self.reported_scan_progress)
            && !self.progress_report_throttle.allows_refresh(Instant::now())
        {
            return;
        }
        self.reported_scan_progress = current_progress;
        let _shell_closed = sender.output(ScanPageOutput::ScanProgressChanged(current_progress));
    }

    fn chosen_scan_targets(&self) -> Vec<PathBuf> {
        self.scan_target_rows
            .iter()
            .map(|target_row| target_row.target_path.clone())
            .collect()
    }

    fn place_scan_targets(
        &mut self,
        incoming_targets: Vec<PathBuf>,
        targets_placement: IncomingTargetsPlacement,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        let placed_targets = placed_scan_targets(
            self.chosen_scan_targets(),
            incoming_targets,
            targets_placement,
        );
        let mut target_rows_guard = self.scan_target_rows.guard();
        target_rows_guard.clear();
        placed_targets.into_iter().for_each(|placed_target| {
            target_rows_guard.push_back(ScanTargetRowInit {
                target_path: placed_target,
                message_catalog: Rc::clone(&message_catalog),
            });
        });
    }

    fn scanner_backend_text(&self) -> String {
        let message_catalog = Rc::clone(&self.message_catalog);
        match &self.scanner_backend_view {
            ScannerBackendView::DetectingBackend => {
                translated_messages::scans::detecting_backend(&message_catalog)
            }
            ScannerBackendView::BackendUndetermined(lookup_failure) => {
                translated_messages::scans::backend_undetermined(&message_catalog, lookup_failure)
            }
            ScannerBackendView::BackendDetected(ScannerBackend::ClamdDaemon) => {
                translated_messages::scans::backend_clamd_daemon(&message_catalog)
            }
            ScannerBackendView::BackendDetected(ScannerBackend::StandaloneClamscan) => {
                translated_messages::scans::backend_clamscan_standalone(&message_catalog)
            }
        }
    }

    fn start_eicar_test(&mut self, start_permit: ScanStartPermit, sender: &ComponentSender<Self>) {
        self.page_notice = ScanPageNotice::NoNoticeShown;
        self.scan_page_state.begin_writing_eicar_file(start_permit);
        let file_list_directory = self.file_list_directory.clone();
        sender.oneshot_command(async move {
            ScanPageCommand::EicarTestFileWritten(
                written_eicar_test_file(file_list_directory).await,
            )
        });
    }

    fn header_subtitle(&self) -> String {
        let message_catalog = Rc::clone(&self.message_catalog);
        match &self.scan_page_state {
            ScanPageState::WaitingForTargets => self.scanner_backend_text(),
            ScanPageState::ScanRunning(RunningScan {
                scan_run,
                cancel_request: CancelRequest::CancelNotRequested,
                ..
            }) if scan_run.scan_outcome.planned_file_count > 0 => format!(
                "{} · {}",
                self.scan_status_title(),
                file_progress_text(
                    &message_catalog,
                    scan_run.scan_outcome.inspected_file_count,
                    scan_run.scan_outcome.planned_file_count
                )
            ),
            ScanPageState::WritingEicarFile | ScanPageState::ScanRunning(_) => {
                self.scan_status_title()
            }
            ScanPageState::ScanFinished(_) => String::new(),
        }
    }

    fn scan_status_title(&self) -> String {
        let message_catalog = Rc::clone(&self.message_catalog);
        match &self.scan_page_state {
            ScanPageState::WaitingForTargets => {
                translated_messages::scans::scan_title(&message_catalog)
            }
            ScanPageState::WritingEicarFile => {
                translated_messages::scans::preparing_label(&message_catalog)
            }
            ScanPageState::ScanRunning(RunningScan {
                cancel_request: CancelRequest::CancelRequested,
                ..
            }) => translated_messages::scans::cancelling_label(&message_catalog),
            ScanPageState::ScanRunning(RunningScan {
                scan_run,
                cancel_request: CancelRequest::CancelNotRequested,
                ..
            }) => match scan_run.scan_targets.as_slice() {
                [single_target] => translated_messages::scans::scanning_name(
                    &message_catalog,
                    scan_target_name(single_target),
                ),
                several_targets => translated_messages::scans::scanning_count_location(
                    &message_catalog,
                    several_targets.len(),
                ),
            },
            ScanPageState::ScanFinished(FinishedScan {
                scan_ending: ScanEnding::ScanCancelled,
                ..
            }) => translated_messages::scans::cancelled_user(&message_catalog),
            ScanPageState::ScanFinished(FinishedScan { scan_run, .. })
                if scan_run.scan_outcome.threats_were_found() =>
            {
                translated_messages::scans::threats_found_scan(&message_catalog)
            }
            ScanPageState::ScanFinished(FinishedScan { scan_run, .. })
                if !scan_run.scan_outcome.scan_problems.is_empty() =>
            {
                translated_messages::scans::not_finish_cleanly(&message_catalog)
            }
            ScanPageState::ScanFinished(_) => {
                translated_messages::scans::no_threats_found(&message_catalog)
            }
        }
    }

    fn reload_known_profiles(&self, sender: &ComponentSender<Self>) {
        let profile_store = self.profile_store.clone();
        sender.oneshot_command(async move {
            ScanPageCommand::ProfilesLoaded(
                run_blocking_profile_task(move || profile_store.load_profiles()).await,
            )
        });
    }

    fn profile_choice_labels(&self) -> gtk::StringList {
        let message_catalog = Rc::clone(&self.message_catalog);
        let choice_labels = self
            .profile_choice
            .choice_rows()
            .iter()
            .map(|profile_choice| profile_choice_label(&message_catalog, profile_choice))
            .collect::<Vec<_>>();
        gtk::StringList::new(&choice_labels.iter().map(String::as_str).collect::<Vec<_>>())
    }

    fn change_target_rows(&mut self, target_rows_change: TargetRowsChange) {
        match target_rows_change {
            TargetRowsChange::KeepTargetRows => {}
            TargetRowsChange::ClearTargetRows => self.scan_target_rows.guard().clear(),
            TargetRowsChange::ReplaceTargetRows { profile_targets } => {
                self.place_scan_targets(
                    expanded_profile_targets(&profile_targets, &glib::home_dir()),
                    IncomingTargetsPlacement::ReplaceKnownTargets,
                );
            }
        }
    }

    fn open_profile_manager(&mut self, root: &adw::ToastOverlay, sender: &ComponentSender<Self>) {
        let message_catalog = Rc::clone(&self.message_catalog);
        let profile_manager = ProfileManagerDialog::builder()
            .launch(ProfileManagerDialogInit {
                profile_store: self.profile_store.clone(),
                message_catalog,
            })
            .forward(
                sender.input_sender(),
                |manager_output| match manager_output {
                    ProfileManagerDialogOutput::ProfilesChanged => ScanPageInput::ProfilesChanged,
                    ProfileManagerDialogOutput::ProfileRunRequested(run_profile) => {
                        ScanPageInput::RunProfileRequested(run_profile)
                    }
                },
            );
        profile_manager.widget().present(Some(root));
        self.profile_manager_view = ProfileManagerView::ManagerOpen {
            _profile_manager: profile_manager,
        };
    }

    fn start_chosen_targets_scan(&mut self, sender: &ComponentSender<Self>) {
        if self.scan_target_rows.is_empty() {
            return;
        }
        if let ManualScanStart::StartPermitted(start_permit) = self.manual_scan_start() {
            self.start_scan(
                start_permit,
                self.chosen_scan_targets(),
                TemporaryScanTarget::NoTemporaryTarget,
                sender,
            );
        }
    }

    fn start_scan(
        &mut self,
        start_permit: ScanStartPermit,
        scan_targets: Vec<PathBuf>,
        temporary_scan_target: TemporaryScanTarget,
        sender: &ComponentSender<Self>,
    ) {
        let sandbox_kind = self.sandbox_kind;
        self.page_notice = ScanPageNotice::NoNoticeShown;
        let scan_run_number = self.next_scan_run_number;
        self.next_scan_run_number = scan_run_number.following_run();
        self.found_threat_rows.guard().clear();
        let running_scan = start_scan_run(
            sandbox_kind,
            sender,
            ScanRunRequest {
                scan_run_number,
                scan_targets,
                extra_exclusion_entries: self.profile_choice.selected_exclusion_entries(),
                file_list_directory: self.file_list_directory.clone(),
                temporary_scan_target,
            },
            ScanRunCommands {
                progress_command: |scan_run_number, progress_batch| {
                    ScanPageCommand::ProgressBatchArrived {
                        scan_run_number,
                        progress_batch,
                    }
                },
                finished_command: |scan_run_number| ScanPageCommand::ScanStreamFinished {
                    scan_run_number,
                },
            },
        );
        self.scan_page_state
            .begin_scan_run(start_permit, running_scan);
    }
}

fn eicar_failure_text(
    message_catalog: &MessageCatalog,
    eicar_failure: &EicarTestFileFailure,
) -> String {
    let failure_detail = match eicar_failure {
        EicarTestFileFailure::WritingInterrupted(interrupted_writing) => {
            interrupted_writing.to_string()
        }
        EicarTestFileFailure::FileUnwritable(write_failure) => write_failure.to_string(),
    };
    translated_messages::scans::not_create_eicar_test(message_catalog, &failure_detail)
}

#[relm4::component(pub)]
impl Component for ScanPage {
    type Init = ScanPageInit;
    type Input = ScanPageInput;
    type Output = ScanPageOutput;
    type CommandOutput = ScanPageCommand;

    view! {
        adw::ToastOverlay {
            #[wrap(Some)]
            set_child = &adw::ToolbarView {
            add_top_bar = &adw::HeaderBar {
                #[wrap(Some)]
                set_title_widget = &adw::WindowTitle {
                    set_title: &translated_messages::scans::scan_title(&model.message_catalog),
                    #[watch]
                    set_subtitle: &model.header_subtitle(),
                },

                pack_start = &gtk::Button {
                    set_icon_name: "document-new-symbolic",
                    set_tooltip_text: Some(&translated_messages::scans::add_files_tooltip(&model.message_catalog)),
                    #[watch]
                    set_visible: model.scan_page_state.shows_scan_settings(),
                    connect_clicked => ScanPageInput::ChooseFilesRequested,
                },

                pack_start = &gtk::Button {
                    set_icon_name: "folder-new-symbolic",
                    set_tooltip_text: Some(&translated_messages::scans::add_folder_manual_tooltip(&model.message_catalog)),
                    #[watch]
                    set_visible: model.scan_page_state.shows_scan_settings(),
                    connect_clicked => ScanPageInput::ChooseFolderRequested,
                },

                pack_end = &gtk::MenuButton {
                    set_icon_name: "view-more-symbolic",
                    set_tooltip_text: Some(&translated_messages::scans::more_tooltip(&model.message_catalog)),
                    #[watch]
                    set_visible: !model.scan_page_state.scan_is_active(),
                    #[wrap(Some)]
                    set_popover = &gtk::Popover {
                        gtk::Box {
                            set_orientation: gtk::Orientation::Vertical,

                            gtk::Button {
                                set_label: &translated_messages::scans::run_eicar_test_label(&model.message_catalog),
                                add_css_class: "flat",
                                #[watch]
                                set_visible: model.scan_page_state.shows_scan_settings(),
                                connect_clicked[sender] => move |clicked_button| {
                                    close_enclosing_popover(clicked_button);
                                    sender.input(ScanPageInput::EicarTestRequested);
                                },
                            },

                            gtk::Button {
                                set_label: &translated_messages::scans::copy_results_label(&model.message_catalog),
                                add_css_class: "flat",
                                #[watch]
                                set_visible: model.scan_page_state.shows_results(),
                                connect_clicked[sender] => move |clicked_button| {
                                    close_enclosing_popover(clicked_button);
                                    sender.input(ScanPageInput::CopyResultsRequested);
                                },
                            },

                            gtk::Button {
                                set_label: &translated_messages::scans::export_results_label(&model.message_catalog),
                                add_css_class: "flat",
                                #[watch]
                                set_visible: model.scan_page_state.shows_results(),
                                connect_clicked[sender] => move |clicked_button| {
                                    close_enclosing_popover(clicked_button);
                                    sender.input(ScanPageInput::ExportResultsRequested);
                                },
                            },
                        },
                    },
                },

                pack_end = &gtk::Button {
                    set_label: &translated_messages::scans::start_scan_label(&model.message_catalog),
                    add_css_class: "suggested-action",
                    #[watch]
                    set_visible: model.scan_page_state.shows_scan_settings(),
                    #[watch]
                    set_sensitive: !model.scan_target_rows.is_empty(),
                    connect_clicked => ScanPageInput::StartScanRequested,
                },

                pack_end = &gtk::Button {
                    set_label: &translated_messages::scans::cancel_manual_label(&model.message_catalog),
                    add_css_class: "destructive-action",
                    #[watch]
                    set_visible: model.scan_page_state.scan_is_active(),
                    #[watch]
                    set_sensitive: model.scan_page_state.accepts_cancel(),
                    connect_clicked => ScanPageInput::CancelScanRequested,
                },
            },

            add_top_bar = &adw::Banner {
                set_title: &translated_messages::scans::lazaret_refuses_clamav_title(&model.message_catalog),
                set_button_label: Some(&translated_messages::scans::details_button(&model.message_catalog)),
                set_action_name: Some("win.show-page"),
                set_action_target_value: Some(&ApplicationPage::ScanEngine.page_name().to_variant()),
                #[watch]
                set_revealed: model.scanner_program_trust == ScannerProgramTrust::ReplaceableProgramRefused,
            },

            #[wrap(Some)]
            set_content = &gtk::ScrolledWindow {
                set_propagate_natural_height: true,
                set_vexpand: true,

                adw::Clamp {
                    set_maximum_size: 720,
                    set_margin_all: 24,

                    gtk::Box {
                        set_orientation: gtk::Orientation::Vertical,
                        set_spacing: 18,

                        gtk::Box {
                            set_orientation: gtk::Orientation::Vertical,
                            set_spacing: 6,
                            #[watch]
                            set_visible: model.scan_page_state.scan_is_active(),

                            gtk::ProgressBar {
                                set_show_text: true,
                                #[watch]
                                show_scan_progress: (&model.message_catalog, model.scan_page_state.scan_progress_view()),
                            },

                            gtk::Label {
                                set_xalign: 0.0,
                                set_use_markup: false,
                                set_ellipsize: gtk::pango::EllipsizeMode::Middle,
                                add_css_class: "dim-label",
                                add_css_class: "caption",
                                #[watch]
                                set_label: &model.scan_page_state.scan_progress_view().detail_text(&model.message_catalog),
                            },
                        },

                        adw::PreferencesGroup {
                            set_title: &translated_messages::scans::profile_title(&model.message_catalog),
                            #[watch]
                            set_visible: model.scan_page_state.shows_scan_settings(),

                            adw::ComboRow {
                                set_title: &translated_messages::scans::profile_short_title(&model.message_catalog),
                                #[track(model.profile_list_reloaded)]
                                #[block_signal(profile_selection_handler)]
                                set_model: Some(&model.profile_choice_labels()),
                                #[watch]
                                #[block_signal(profile_selection_handler)]
                                set_selected: model.profile_choice.selected_row_position(),
                                connect_selected_notify[sender] => move |profile_row| {
                                    sender.input(ScanPageInput::ProfileRowSelected {
                                        row_position: profile_row.selected() as usize,
                                    });
                                } @profile_selection_handler,

                                add_suffix = &gtk::Button {
                                    set_icon_name: "emblem-system-symbolic",
                                    set_tooltip_text: Some(&translated_messages::scans::manage_profiles_tooltip(&model.message_catalog)),
                                    set_valign: gtk::Align::Center,
                                    add_css_class: "flat",
                                    connect_clicked => ScanPageInput::ManageProfilesRequested,
                                },
                            },
                        },

                        adw::PreferencesGroup {
                            set_title: &translated_messages::scans::targets_manual_title(&model.message_catalog),
                            #[watch]
                            set_visible: model.scan_page_state.shows_scan_settings(),

                            #[local_ref]
                            scan_target_list -> gtk::ListBox {
                                add_css_class: "boxed-list",
                                set_selection_mode: gtk::SelectionMode::None,
                                #[wrap(Some)]
                                set_placeholder = &gtk::Box {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_spacing: 12,
                                    set_margin_top: 36,
                                    set_margin_bottom: 36,
                                    set_halign: gtk::Align::Center,

                                    gtk::Image {
                                        set_icon_name: Some("folder-open-symbolic"),
                                        set_pixel_size: 48,
                                        add_css_class: "dim-label",
                                    },

                                    gtk::Label {
                                        set_label: &translated_messages::scans::drop_files_folders_label(&model.message_catalog),
                                        add_css_class: "title-4",
                                    },

                                    gtk::Box {
                                        set_spacing: 12,
                                        set_halign: gtk::Align::Center,

                                        gtk::Button {
                                            set_label: &translated_messages::scans::add_files_label(&model.message_catalog),
                                            add_css_class: "pill",
                                            connect_clicked => ScanPageInput::ChooseFilesRequested,
                                        },

                                        gtk::Button {
                                            set_label: &translated_messages::scans::add_folder_label(&model.message_catalog),
                                            add_css_class: "pill",
                                            connect_clicked => ScanPageInput::ChooseFolderRequested,
                                        },
                                    },
                                },
                            },
                        },

                        adw::PreferencesGroup {
                            set_title: &translated_messages::scans::found_far_scan_title(&model.message_catalog),
                            set_margin_top: 12,
                            #[watch]
                            set_visible: model.scan_page_state.scan_is_active() && !model.found_threat_rows.is_empty(),

                            #[local_ref]
                            found_threat_list -> gtk::ListBox {
                                add_css_class: "boxed-list",
                                set_selection_mode: gtk::SelectionMode::None,
                            },
                        },

                        gtk::Label {
                            set_xalign: 0.0,
                            set_wrap: true,
                            add_css_class: "error",
                            #[watch]
                            set_visible: shows_page_notice(&model.page_notice),
                            #[watch]
                            set_label: &describe_page_notice(&model.message_catalog, &model.page_notice),
                        },

                        #[local_ref]
                        scan_results_widget -> gtk::Box {
                            #[watch]
                            set_visible: model.scan_page_state.shows_results(),
                        },

                        #[local_ref]
                        scan_options_widget -> gtk::Box {
                            #[watch]
                            set_visible: model.scan_page_state.shows_scan_settings(),
                        },

                        #[local_ref]
                        system_scan_widget -> gtk::Box {},

                        #[local_ref]
                        recent_scans_widget -> adw::PreferencesGroup {
                            #[watch]
                            set_visible: model.scan_page_state.shows_scan_settings(),
                        },

                        #[local_ref]
                        exclusions_widget -> adw::PreferencesGroup {
                            #[watch]
                            set_visible: model.scan_page_state.shows_scan_settings(),
                        },
                    },
                },
            },
            },
        }
    }

    fn init(
        page_init: ScanPageInit,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let message_catalog = page_init.message_catalog;
        let moment_formatters = page_init.moment_formatters;
        let sandbox_kind = page_init.sandbox_kind;
        let scan_target_rows = FactoryVecDeque::builder()
            .launch(gtk::ListBox::default())
            .forward(sender.input_sender(), |row_output| match row_output {
                ScanTargetRowOutput::RemoveRequested(row_index) => {
                    ScanPageInput::RemoveTargetRequested(row_index)
                }
            });
        let drop_target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let drop_input_sender = sender.input_sender().clone();
        drop_target.connect_drop(move |_drop_target, dropped_value, _horizontal, _vertical| {
            drop_input_sender.emit(ScanPageInput::ScanTargetsAdded(dropped_file_paths(
                dropped_value,
            )));
            true
        });
        root.add_controller(drop_target);
        let startup_backend_preference = scanner_backend_preference(&application_settings());
        sender.oneshot_command(async move {
            match ScannerProgramPaths::locate_trusted_programs_in_background(sandbox_kind).await {
                Ok(scanner_programs) => ScanPageCommand::ScannerBackendDetected {
                    scanner_backend: choose_scanner_backend(
                        sandbox_kind,
                        startup_backend_preference,
                        &scanner_programs,
                    )
                    .await,
                    scanner_program_trust: scanner_program_trust(&scanner_programs),
                },
                Err(lookup_failure) => ScanPageCommand::ScannerLookupFailed(lookup_failure),
            }
        });
        let model = Self {
            message_catalog: Rc::clone(&message_catalog),
            sandbox_kind,
            profile_store: page_init.profile_store,
            profile_choice: ScanProfileChoice::without_profiles(),
            profile_manager_view: ProfileManagerView::ManagerClosed,
            profile_list_reloaded: false,
            activity_history: page_init.activity_history.clone(),
            file_list_directory: page_init.file_list_directory,
            scan_page_state: ScanPageState::WaitingForTargets,
            next_scan_run_number: ScanRunNumber::FIRST_RUN,
            found_threat_rows: FactoryVecDeque::builder()
                .launch(gtk::ListBox::default())
                .detach(),
            scan_results_section: ScanResultsSection::builder()
                .launch(ScanResultsSectionInit {
                    message_catalog: Rc::clone(&message_catalog),
                    sandbox_kind,
                    quarantine_vault: page_init.quarantine_vault,
                    dismiss_label: translated_messages::scans::new_scan_button(&message_catalog),
                })
                .forward(
                    sender.input_sender(),
                    |section_output| match section_output {
                        ScanResultsSectionOutput::QuarantineEntriesChanged => {
                            ScanPageInput::QuarantineEntriesChanged
                        }
                        ScanResultsSectionOutput::ResultsDismissRequested => {
                            ScanPageInput::NewScanRequested
                        }
                        ScanResultsSectionOutput::ToastRequested(toast_message) => {
                            ScanPageInput::ToastRequested(toast_message)
                        }
                        ScanResultsSectionOutput::ClamavReportConfirmed(report_request) => {
                            ScanPageInput::ClamavReportConfirmed(report_request)
                        }
                    },
                ),
            scan_target_rows,
            scanner_backend_view: ScannerBackendView::DetectingBackend,
            scanner_program_trust: ScannerProgramTrust::ProgramsTrusted,
            scan_options_section: ScanOptionsSection::builder()
                .launch(ScanOptionsSectionInit {
                    moment_formatters: Rc::clone(&moment_formatters),
                    message_catalog: Rc::clone(&message_catalog),
                })
                .detach(),
            device_scan_activity: DeviceScanActivity::DeviceScanIdle,
            reported_scan_activity: PageScanActivity::PageScanIdle,
            reported_scan_progress: ManualScanProgress::ManualScanIdle,
            progress_report_throttle: RefreshThrottle::starting_at(
                PROGRESS_REPORT_INTERVAL,
                Instant::now(),
            ),
            recent_scans_group: ActivityHistoryGroup::builder()
                .launch(ActivityHistoryGroupInit {
                    message_catalog: Rc::clone(&message_catalog),
                    moment_formatters: Rc::clone(&moment_formatters),
                    activity_history: page_init.activity_history,
                    history_filter: ActivityHistoryFilter::ManualScans,
                    group_title: translated_messages::scans::recent_scans_title(&message_catalog),
                    group_description:
                        translated_messages::scans::started_lazaret_newest_description(
                            &message_catalog,
                        ),
                })
                .detach(),
            exclusions_section: ScanExclusionsSection::builder()
                .launch(ScanExclusionsSectionInit {
                    message_catalog: Rc::clone(&message_catalog),
                })
                .detach(),
            system_scan_section: SystemScanSection::builder()
                .launch(SystemScanSectionInit {
                    message_catalog: Rc::clone(&message_catalog),
                    moment_formatters: Rc::clone(&moment_formatters),
                    system_bus: page_init.system_bus,
                })
                .forward(
                    sender.input_sender(),
                    |section_output| match section_output {
                        SystemScanSectionOutput::EvidenceRefreshRequested => {
                            ScanPageInput::EvidenceRefreshRequested
                        }
                        SystemScanSectionOutput::ToastPrepared(prepared_toast) => {
                            ScanPageInput::SystemScanToastShown(prepared_toast)
                        }
                    },
                ),
            toaster: Toaster::new(&root),
            page_notice: ScanPageNotice::NoNoticeShown,
        };
        model.reload_known_profiles(&sender);
        let scan_target_list = model.scan_target_rows.widget();
        let found_threat_list = model.found_threat_rows.widget();
        let scan_results_widget = model.scan_results_section.widget();
        let scan_options_widget = model.scan_options_section.widget();
        let system_scan_widget = model.system_scan_section.widget();
        let recent_scans_widget = model.recent_scans_group.widget();
        let exclusions_widget = model.exclusions_section.widget();
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        page_input: ScanPageInput,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        self.profile_list_reloaded = false;
        match page_input {
            ScanPageInput::ChooseFilesRequested => deliver_local_outcome(
                sender.input_sender().clone(),
                chosen_files_to_open(translated_messages::scans::choose_files_scan(
                    &message_catalog,
                )),
                |chosen_paths| {
                    (!chosen_paths.is_empty())
                        .then_some(ScanPageInput::ScanTargetsAdded(chosen_paths))
                },
            ),
            ScanPageInput::ChooseFolderRequested => deliver_local_outcome(
                sender.input_sender().clone(),
                chosen_folders_to_open(translated_messages::scans::choose_folder_scan(
                    &message_catalog,
                )),
                |chosen_paths| {
                    (!chosen_paths.is_empty())
                        .then_some(ScanPageInput::ScanTargetsAdded(chosen_paths))
                },
            ),
            ScanPageInput::ScanTargetsChosen(scan_targets) => {
                self.place_scan_targets(
                    scan_targets,
                    IncomingTargetsPlacement::ReplaceKnownTargets,
                );
                self.start_chosen_targets_scan(&sender);
            }
            ScanPageInput::ScanTargetsAdded(added_targets) => {
                self.place_scan_targets(
                    added_targets,
                    IncomingTargetsPlacement::AppendToKnownTargets,
                );
                self.scan_page_state.return_to_targets();
            }
            ScanPageInput::ProfileRowSelected { row_position } => {
                let target_rows_change = self.profile_choice.choose_row(row_position);
                self.change_target_rows(target_rows_change);
            }
            ScanPageInput::ManageProfilesRequested => {
                self.open_profile_manager(root, &sender);
            }
            ScanPageInput::ProfilesChanged => self.reload_known_profiles(&sender),
            ScanPageInput::RunProfileRequested(run_profile) => {
                let target_rows_change = self.profile_choice.run_profile(run_profile);
                self.profile_list_reloaded = true;
                self.change_target_rows(target_rows_change);
                self.start_chosen_targets_scan(&sender);
            }
            ScanPageInput::DeviceScanActivityChanged(device_scan_activity) => {
                self.device_scan_activity = device_scan_activity;
            }
            ScanPageInput::QuickScanRequested => {
                if let ManualScanStart::StartPermitted(start_permit) = self.manual_scan_start() {
                    self.start_scan(
                        start_permit,
                        vec![
                            glib::user_special_dir(glib::UserDirectory::Downloads)
                                .unwrap_or_else(|| glib::home_dir().join("Downloads")),
                        ],
                        TemporaryScanTarget::NoTemporaryTarget,
                        &sender,
                    );
                }
            }
            ScanPageInput::RemoveTargetRequested(row_index) => {
                self.scan_target_rows
                    .guard()
                    .remove(row_index.current_index());
            }
            ScanPageInput::StartScanRequested => self.start_chosen_targets_scan(&sender),
            ScanPageInput::EicarTestRequested => {
                if let ManualScanStart::StartPermitted(start_permit) = self.manual_scan_start() {
                    self.start_eicar_test(start_permit, &sender);
                }
            }
            ScanPageInput::CancelScanRequested => self.scan_page_state.request_cancel(),
            ScanPageInput::NewScanRequested => self.scan_page_state.return_to_targets(),
            ScanPageInput::CopyResultsRequested => {
                self.scan_results_section
                    .emit(ScanResultsSectionInput::CopyReportRequested);
            }
            ScanPageInput::ExportResultsRequested => {
                self.scan_results_section
                    .emit(ScanResultsSectionInput::ExportReportRequested);
            }
            ScanPageInput::ToastRequested(toast_message) => self.toaster.toast(&toast_message),
            ScanPageInput::SystemScanToastShown(system_scan_toast) => {
                self.toaster
                    .add_toast(system_scan_toast.shown_toast(&message_catalog));
            }
            ScanPageInput::EvidenceUpdated(EvidenceUpdate::Gathered(gathered_evidence)) => {
                self.system_scan_section
                    .emit(SystemScanSectionInput::EvidenceGathered(gathered_evidence));
            }
            ScanPageInput::EvidenceUpdated(EvidenceUpdate::RefreshChanged(_evidence_refresh)) => {}
            ScanPageInput::EvidenceRefreshRequested => {
                let _shell_closed = sender.output(ScanPageOutput::EvidenceRefreshRequested);
            }
            ScanPageInput::QuarantineEntriesChanged => {
                let _shell_closed = sender.output(ScanPageOutput::QuarantineEntriesChanged);
            }
            ScanPageInput::ClamavReportConfirmed(report_request) => {
                let _shell_closed =
                    sender.output(ScanPageOutput::ClamavReportConfirmed(report_request));
            }
            ScanPageInput::HistoryReloadRequested => {
                self.recent_scans_group
                    .emit(ActivityHistoryGroupInput::ReloadRequested);
            }
        }
        self.report_scan_activity(&sender);
    }

    fn update_cmd(
        &mut self,
        page_command: ScanPageCommand,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        self.profile_list_reloaded = false;
        match page_command {
            ScanPageCommand::ProfilesLoaded(Ok(reloaded_profiles)) => {
                let target_rows_change = self
                    .profile_choice
                    .replace_known_profiles(reloaded_profiles);
                self.profile_list_reloaded = true;
                self.change_target_rows(target_rows_change);
            }
            ScanPageCommand::ProfilesLoaded(Err(load_failure)) => {
                log_failure_to_journal("loading the scan profiles failed", &load_failure);
                self.page_notice = ScanPageNotice::ProfilesUnloadable(load_failure);
            }
            ScanPageCommand::EicarTestFileWritten(write_outcome) => {
                if let ScanStartPermission::ScanMayStart(start_permit) =
                    self.scan_page_state.written_eicar_file_permission()
                {
                    match write_outcome {
                        Ok(eicar_file) => {
                            let eicar_path = eicar_file.path().to_path_buf();
                            self.start_scan(
                                start_permit,
                                vec![eicar_path],
                                TemporaryScanTarget::EicarTestFile {
                                    _eicar_file_kept: eicar_file,
                                },
                                &sender,
                            );
                        }
                        Err(eicar_failure) => {
                            self.scan_page_state.abandon_scan_start(start_permit);
                            self.page_notice =
                                ScanPageNotice::EicarTestFileUnwritable(eicar_failure);
                        }
                    }
                }
            }
            ScanPageCommand::ProgressBatchArrived {
                scan_run_number,
                progress_batch,
            } => {
                let newly_found_threats = self.scan_page_state.absorb_progress_batch(
                    scan_run_number,
                    progress_batch,
                    Instant::now(),
                );
                let mut threat_rows_guard = self.found_threat_rows.guard();
                newly_found_threats.into_iter().for_each(|detected_threat| {
                    threat_rows_guard.push_back(FoundThreatRowInit {
                        detected_threat,
                        message_catalog: Rc::clone(&message_catalog),
                    });
                });
            }
            ScanPageCommand::ScanStreamFinished { scan_run_number } => {
                match self
                    .scan_page_state
                    .finish_scan_stream(scan_run_number, Instant::now())
                {
                    ScanStreamEnding::ScanRunFinished(finished_scan) => {
                        self.scan_results_section
                            .emit(ScanResultsSectionInput::ResultsShown(
                                finished_results_view(&message_catalog, finished_scan),
                            ));
                        let new_entry =
                            finished_scan_activity(finished_scan, ScanOrigin::ManualScan);
                        notify_finished_scan(&message_catalog, finished_scan);
                        let activity_history = self.activity_history.clone();
                        sender.oneshot_command(async move {
                            ScanPageCommand::ActivityRecordingFinished(
                                activity_history.record_activity(new_entry).await,
                            )
                        });
                    }
                    ScanStreamEnding::StaleStreamIgnored => {}
                }
            }
            ScanPageCommand::ScannerBackendDetected {
                scanner_backend,
                scanner_program_trust,
            } => {
                self.scanner_backend_view = ScannerBackendView::BackendDetected(scanner_backend);
                self.scanner_program_trust = scanner_program_trust;
            }
            ScanPageCommand::ScannerLookupFailed(lookup_failure) => {
                self.scanner_backend_view = ScannerBackendView::BackendUndetermined(lookup_failure);
            }
            ScanPageCommand::ActivityRecordingFinished(Ok(())) => {
                self.recent_scans_group
                    .emit(ActivityHistoryGroupInput::ReloadRequested);
                let _shell_closed = sender.output(ScanPageOutput::ActivityRecorded);
            }
            ScanPageCommand::ActivityRecordingFinished(Err(recording_failure)) => {
                log_failure_to_journal(
                    "recording the scan in the history failed",
                    &recording_failure,
                );
                self.page_notice = ScanPageNotice::ScanNotRecorded(recording_failure);
            }
        }
        self.report_scan_activity(&sender);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum IncomingTargetsPlacement {
    ReplaceKnownTargets,
    AppendToKnownTargets,
}

fn placed_scan_targets(
    known_targets: Vec<PathBuf>,
    incoming_targets: Vec<PathBuf>,
    targets_placement: IncomingTargetsPlacement,
) -> Vec<PathBuf> {
    let kept_targets = match targets_placement {
        IncomingTargetsPlacement::ReplaceKnownTargets => Vec::new(),
        IncomingTargetsPlacement::AppendToKnownTargets => known_targets,
    };
    incoming_targets
        .into_iter()
        .fold(kept_targets, |mut placed_targets, incoming_target| {
            if !placed_targets.contains(&incoming_target) {
                placed_targets.push(incoming_target);
            }
            placed_targets
        })
}

#[cfg(test)]
mod scan_target_placement_tests {
    use std::path::PathBuf;

    use super::{IncomingTargetsPlacement, placed_scan_targets};

    fn target_paths(path_texts: &[&str]) -> Vec<PathBuf> {
        path_texts.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn handed_over_targets_replace_the_earlier_ones() {
        assert_eq!(
            placed_scan_targets(
                target_paths(&["/home/sample/Documents"]),
                target_paths(&["/home/sample/Downloads/invoice.exe"]),
                IncomingTargetsPlacement::ReplaceKnownTargets,
            ),
            target_paths(&["/home/sample/Downloads/invoice.exe"])
        );
    }

    #[test]
    fn added_targets_follow_the_earlier_ones_without_repeating_any() {
        assert_eq!(
            placed_scan_targets(
                target_paths(&["/home/sample/Documents"]),
                target_paths(&[
                    "/home/sample/Music",
                    "/home/sample/Documents",
                    "/home/sample/Music",
                ]),
                IncomingTargetsPlacement::AppendToKnownTargets,
            ),
            target_paths(&["/home/sample/Documents", "/home/sample/Music"])
        );
    }
}

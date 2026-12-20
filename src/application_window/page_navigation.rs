use std::{path::PathBuf, rc::Rc};

use futures::StreamExt;
use jiff::Timestamp;
use protection_status_proxy::{LatestDetection, ProtectionState};
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller,
    abstractions::Toaster, actions::RelmAction, adw, adw::prelude::*, gtk, gtk::glib,
};

use crate::{
    application_window::{
        application_actions::{
            ClearHistoryAction, ExportHistoryAction, HelpAction, OpenDetectionAction,
            OpenDetectionsAction, QuickScanAction, ScanPathsAction, ShowPageAction,
            UpdateDefinitionsAction, register_application_action, register_window_action,
        },
        application_pages::{ALL_APPLICATION_PAGES, ApplicationPage},
        history_menu_actions::{
            ClearHistoryChoice, HistoryExportChoice, HistoryExportFormat, clear_history_dialog,
            exported_history_file, history_export_dialog,
        },
        keyboard_shortcuts_dialog::page_help_url,
        protection_evidence_refresh::{
            EvidenceRefresh, EvidenceRefreshTransition, EvidenceRefreshTrigger, GatheredEvidence,
            GatheringStart,
        },
        scan_slot_arbiter::{ScanSlot, ScanSlotEvent, ScanSlotReply, ScanSlotTransition},
        sidebar_area_status::{
            AreaReportProgress, AreaSummary, SidebarAreaSummary, area_report_progress,
            evidence_area_summaries, with_reported_summaries,
        },
        sidebar_navigation::sidebar_navigation_column::{
            SidebarNavigationColumn, SidebarNavigationColumnInit, SidebarNavigationColumnInput,
        },
        start_page_choice::{
            StartPageRequest, StartPageState, StartPageTransition, initial_start_page,
            start_page_after_evidence,
        },
    },
    findings::{
        detections_page::{
            background_detections_page::{
                BackgroundDetectionsPage, BackgroundDetectionsPageInit,
                BackgroundDetectionsPageInput, BackgroundDetectionsPageOutput,
            },
            detections_view_state::LatestOpenDetection,
        },
        quarantine_page::quarantine_entries_page::{
            QuarantineEntriesPage, QuarantineEntriesPageInit, QuarantineEntriesPageInput,
            QuarantineEntriesPageOutput,
        },
        sent_samples_page::{
            sent_samples_component::{SentSamplesPage, SentSamplesPageInit, SentSamplesPageInput},
            sent_samples_state::SentSamplesPageOutput,
        },
        trusted_detections_page::trusted_detections_component::{
            TrustedDetectionsPage, TrustedDetectionsPageInit, TrustedDetectionsPageInput,
            TrustedDetectionsPageOutput,
        },
    },
    host_services::{
        activity_history::activity_history_database::{
            ActivityEntryRecord, ActivityHistory, ActivityHistoryFailure,
        },
        clamav_programs::clamav_report_submission::ClamavReportRequest,
        desktop::{
            application_directories::application_config_directory,
            failure_journal_log::log_failure_to_journal, flatpak_sandbox::SandboxKind,
            locale_formatting::MomentFormatters, running_instance_forwarding::paths_from_bytes,
        },
        lazaret_database::locked_database_connection::lazaret_database_path,
        protection_evidence::host_protection_evidence::{
            ProtectionEvidence, WATCHED_SERVICE_UNITS, gather_protection_evidence,
            lazaret_schedule_is_enabled,
        },
        protection_status_publisher::{
            protection_status_interface::StatusUpdate,
            protection_status_mapping::{
                published_detection_count, published_scan_progress, signature_freshness,
            },
            status_publication::{StatusPublisher, StatusUpdateChannel},
        },
        quarantine_vault::quarantine_entry_database::QuarantineVault,
        systemd_bus::host_systemd_units::{
            SystemBusAccess, UnitActivity, UserBusAccess, user_service_activity_changes,
            watched_unit_changes,
        },
    },
    scans::{
        manual_scan_page::{
            scan_page_component::{ScanPage, ScanPageInit, ScanPageInput, ScanPageOutput},
            scan_profiles_dialog::scan_profile_store::ScanProfileStore,
        },
        on_access_page::{
            on_access_component::{OnAccessPage, OnAccessPageInit, OnAccessPageInput},
            on_access_state::OnAccessPageOutput,
        },
        removable_drives_page::{
            removable_drives_component::{
                RemovableDrivesPage, RemovableDrivesPageInit, RemovableDrivesPageInput,
            },
            removable_drives_state::RemovableDrivesPageOutput,
        },
        scan_engine_page::{
            scan_engine_component::{ScanEnginePage, ScanEnginePageInit, ScanEnginePageInput},
            scan_engine_state::ScanEnginePageOutput,
        },
        scheduled_scans_page::{
            scan_schedule_units::SERVICE_FILE_NAME as SCHEDULED_SCAN_SERVICE_UNIT,
            scheduled_scans_component::{
                ScheduledScansPage, ScheduledScansPageInit, ScheduledScansPageInput,
            },
            scheduled_scans_state::ScheduledScansPageOutput,
        },
    },
    shared_widgets::{
        awaited_dialogs::{
            TextExportOutcome, alert_choice, deliver_local_outcome, describe_export_failure,
            exported_text,
        },
        component_streams::{RunningStream, run_stream},
        database_migration_failure_text::describe_history_failure,
        scan_runs::scan_run_progress::{ManualScanProgress, PageScanActivity},
    },
    signatures::{
        database_updates_page::{
            database_updates_component::{
                DatabaseUpdatesPage, DatabaseUpdatesPageInit, DatabaseUpdatesPageInput,
            },
            database_updates_state::DatabaseUpdatesPageOutput,
        },
        signature_sources_page::signature_sources_component::{
            SignatureSourcesPage, SignatureSourcesPageInit, SignatureSourcesPageInput,
            SignatureSourcesPageOutput,
        },
    },
    translated_messages,
    translated_messages::MessageCatalog,
};

pub struct PageNavigationInit {
    pub message_catalog: Rc<MessageCatalog>,
    pub moment_formatters: Rc<MomentFormatters>,
    pub system_bus: SystemBusAccess,
    pub user_bus: UserBusAccess,
    pub sandbox_kind: SandboxKind,
    pub quarantine_vault: QuarantineVault,
    pub data_directory: PathBuf,
    pub window_root: adw::ApplicationWindow,
    pub startup_page: StartPageRequest,
    pub startup_scan_targets: Vec<PathBuf>,
}

pub struct PageNavigation {
    pub message_catalog: Rc<MessageCatalog>,
    moment_formatters: Rc<MomentFormatters>,
    system_bus: SystemBusAccess,
    user_bus: UserBusAccess,
    sandbox_kind: SandboxKind,
    visible_page: ApplicationPage,
    sidebar_column: Controller<SidebarNavigationColumn>,
    start_page_state: StartPageState,
    shows_content_when_narrow: bool,
    scan_page: Controller<ScanPage>,
    removable_drives_page: Controller<RemovableDrivesPage>,
    scan_slot: ScanSlot,
    toaster: Toaster,
    quarantine_page: Controller<QuarantineEntriesPage>,
    activity_history: ActivityHistory,
    signature_sources_page: Controller<SignatureSourcesPage>,
    database_updates_page: Controller<DatabaseUpdatesPage>,
    scan_engine_page: Controller<ScanEnginePage>,
    on_access_page: Controller<OnAccessPage>,
    scheduled_scans_page: Controller<ScheduledScansPage>,
    detections_page: Controller<BackgroundDetectionsPage>,
    trusted_detections_page: Controller<TrustedDetectionsPage>,
    sent_samples_page: Controller<SentSamplesPage>,
    evidence_refresh: EvidenceRefresh,
    gathered_evidence: GatheredEvidence,
    area_summaries: Vec<SidebarAreaSummary>,
    status_publisher: StatusPublisher,
    manual_scan_progress: ManualScanProgress,
    scheduled_scan_activity: UnitActivity,
    _unit_watch: RunningStream,
    _scheduled_scan_watch: RunningStream,
}

#[derive(Debug)]
pub enum PageNavigationInput {
    PageShown(ApplicationPage),
    NarrowContentToggled(bool),
    QuickScanRequested,
    SignatureUpdateRequested,
    ScanTargetsReceived(Vec<PathBuf>),
    ScanPathsForwarded(Vec<PathBuf>),
    DetectionsListRequested,
    DetectionRequestedForFile(PathBuf),
    QuarantineEntriesChanged,
    ActivityRecorded,
    SignaturesUpdated,
    UnresolvedDetectionsChanged(usize),
    LatestDetectionChanged(LatestOpenDetection),
    QuarantineEntriesReloaded,
    AreaSummaryReported(SidebarAreaSummary),
    EvidenceRefreshRequested,
    ManualScanActivityChanged(PageScanActivity),
    ManualScanProgressChanged(ManualScanProgress),
    DeviceScanSlotRequested { drive_name: String },
    DeviceScanEnded,
    SubmissionsChanged,
    ClamavReportConfirmed(ClamavReportRequest),
    UploadNoticeReceived(String),
    EntrySubmissionRequested { entry_id: i64 },
    QuarantinedFileSubmissionRequested(PathBuf),
    HistoryExportRequested,
    HistoryExportFormatChosen(HistoryExportFormat),
    HistoryClearRequested,
    HistoryClearConfirmed,
    HelpRequested,
    HelpOpenFailed(gtk::glib::Error),
}

#[derive(Debug)]
pub enum PageNavigationCommand {
    EvidenceGathered {
        protection_evidence: Box<ProtectionEvidence>,
        gathered_at: Timestamp,
    },
    WatchedUnitChanged,
    ScheduledScanActivityChanged(zbus::Result<UnitActivity>),
    HistoryLoadedForExport {
        export_format: HistoryExportFormat,
        load_outcome: Result<Vec<ActivityEntryRecord>, ActivityHistoryFailure>,
    },
    HistoryExportFinished(TextExportOutcome),
    HistoryCleared(Result<(), ActivityHistoryFailure>),
}

#[derive(Debug)]
pub enum PageNavigationOutput {
    WindowPresentRequested,
    UnresolvedDetectionsChanged(usize),
}

fn page_root(
    message_catalog: &MessageCatalog,
    application_page: ApplicationPage,
    page_widget: &impl IsA<gtk::Widget>,
) -> adw::NavigationPage {
    adw::NavigationPage::builder()
        .title(application_page.page_title(message_catalog))
        .tag(application_page.page_name())
        .child(page_widget)
        .build()
}

fn narrow_layout_breakpoint(split_view: &adw::NavigationSplitView) -> adw::Breakpoint {
    let narrow_breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        640.0,
        adw::LengthUnit::Sp,
    ));
    narrow_breakpoint.add_setter(split_view, "collapsed", Some(&true.to_value()));
    narrow_breakpoint
}

fn forwarded_scan_output(scan_output: ScanPageOutput) -> PageNavigationInput {
    match scan_output {
        ScanPageOutput::ScanActivityChanged(scan_activity) => {
            PageNavigationInput::ManualScanActivityChanged(scan_activity)
        }
        ScanPageOutput::ScanProgressChanged(scan_progress) => {
            PageNavigationInput::ManualScanProgressChanged(scan_progress)
        }
        ScanPageOutput::QuarantineEntriesChanged => PageNavigationInput::QuarantineEntriesChanged,
        ScanPageOutput::ActivityRecorded => PageNavigationInput::ActivityRecorded,
        ScanPageOutput::ClamavReportConfirmed(report_request) => {
            PageNavigationInput::ClamavReportConfirmed(report_request)
        }
    }
}

fn forwarded_removable_drives_output(
    removable_drives_output: RemovableDrivesPageOutput,
) -> PageNavigationInput {
    match removable_drives_output {
        RemovableDrivesPageOutput::ScanSlotRequested { drive_name } => {
            PageNavigationInput::DeviceScanSlotRequested { drive_name }
        }
        RemovableDrivesPageOutput::DeviceScanEnded => PageNavigationInput::DeviceScanEnded,
        RemovableDrivesPageOutput::AreaSummaryChanged(area_summary) => {
            reported_area_summary(ApplicationPage::RemovableDrives, area_summary)
        }
        RemovableDrivesPageOutput::QuarantineEntriesChanged => {
            PageNavigationInput::QuarantineEntriesChanged
        }
        RemovableDrivesPageOutput::ActivityRecorded => PageNavigationInput::ActivityRecorded,
        RemovableDrivesPageOutput::ClamavReportConfirmed(report_request) => {
            PageNavigationInput::ClamavReportConfirmed(report_request)
        }
    }
}

const fn reported_area_summary(
    application_page: ApplicationPage,
    area_summary: AreaSummary,
) -> PageNavigationInput {
    PageNavigationInput::AreaSummaryReported(SidebarAreaSummary {
        application_page,
        area_summary,
    })
}

fn device_scan_started_toast(message_catalog: &MessageCatalog, drive_name: &str) -> adw::Toast {
    let started_toast = adw::Toast::builder()
        .title(translated_messages::window::scanning_drive_title(
            message_catalog,
            drive_name,
        ))
        .use_markup(false)
        .build();
    started_toast.set_button_label(Some(
        &translated_messages::window::open_removable_drives_button(message_catalog),
    ));
    started_toast.set_action_name(Some("win.show-page"));
    started_toast.set_action_target_value(Some(
        &ApplicationPage::RemovableDrives.page_name().to_variant(),
    ));
    started_toast
}

fn forwarded_detections_output(
    detections_output: BackgroundDetectionsPageOutput,
) -> PageNavigationInput {
    match detections_output {
        BackgroundDetectionsPageOutput::UnresolvedCountChanged(unresolved_detections) => {
            PageNavigationInput::UnresolvedDetectionsChanged(unresolved_detections)
        }
        BackgroundDetectionsPageOutput::LatestDetectionChanged(latest_detection) => {
            PageNavigationInput::LatestDetectionChanged(latest_detection)
        }
        BackgroundDetectionsPageOutput::QuarantineReloadNeeded => {
            PageNavigationInput::QuarantineEntriesChanged
        }
        BackgroundDetectionsPageOutput::AreaSummaryChanged(area_summary) => {
            reported_area_summary(ApplicationPage::Detections, area_summary)
        }
        BackgroundDetectionsPageOutput::EvidenceRefreshRequested => {
            PageNavigationInput::EvidenceRefreshRequested
        }
        BackgroundDetectionsPageOutput::SubmissionRequestedForFile(original_path) => {
            PageNavigationInput::QuarantinedFileSubmissionRequested(original_path)
        }
    }
}

const fn forwarded_database_updates_output(
    database_updates_output: DatabaseUpdatesPageOutput,
) -> PageNavigationInput {
    match database_updates_output {
        DatabaseUpdatesPageOutput::EvidenceRefreshRequested => {
            PageNavigationInput::EvidenceRefreshRequested
        }
        DatabaseUpdatesPageOutput::SignaturesUpdated => PageNavigationInput::SignaturesUpdated,
        DatabaseUpdatesPageOutput::ActivityRecorded => PageNavigationInput::ActivityRecorded,
    }
}

fn forwarded_sent_samples_output(
    sent_samples_output: SentSamplesPageOutput,
) -> PageNavigationInput {
    match sent_samples_output {
        SentSamplesPageOutput::AreaSummaryChanged(area_summary) => {
            reported_area_summary(ApplicationPage::SentSamples, area_summary)
        }
        SentSamplesPageOutput::UploadNoticeReady(notice_text) => {
            PageNavigationInput::UploadNoticeReceived(notice_text)
        }
    }
}

const fn forwarded_trusted_detections_output(
    trusted_detections_output: TrustedDetectionsPageOutput,
) -> PageNavigationInput {
    match trusted_detections_output {
        TrustedDetectionsPageOutput::EvidenceRefreshRequested => {
            PageNavigationInput::EvidenceRefreshRequested
        }
    }
}

const fn forwarded_signature_sources_output(
    signature_sources_output: SignatureSourcesPageOutput,
) -> PageNavigationInput {
    match signature_sources_output {
        SignatureSourcesPageOutput::EvidenceRefreshRequested => {
            PageNavigationInput::EvidenceRefreshRequested
        }
    }
}

const fn forwarded_scan_engine_output(
    scan_engine_output: ScanEnginePageOutput,
) -> PageNavigationInput {
    match scan_engine_output {
        ScanEnginePageOutput::EvidenceRefreshRequested => {
            PageNavigationInput::EvidenceRefreshRequested
        }
    }
}

const fn forwarded_on_access_output(on_access_output: OnAccessPageOutput) -> PageNavigationInput {
    match on_access_output {
        OnAccessPageOutput::EvidenceRefreshRequested => {
            PageNavigationInput::EvidenceRefreshRequested
        }
    }
}

const fn forwarded_scheduled_scans_output(
    scheduled_scans_output: ScheduledScansPageOutput,
) -> PageNavigationInput {
    match scheduled_scans_output {
        ScheduledScansPageOutput::EvidenceRefreshRequested => {
            PageNavigationInput::EvidenceRefreshRequested
        }
    }
}

fn register_page_actions(
    window_root: &adw::ApplicationWindow,
    sender: &ComponentSender<PageNavigation>,
) {
    let page_sender = sender.clone();
    register_window_action(
        window_root,
        RelmAction::<ShowPageAction>::new_with_target_value(move |_action, page_name: String| {
            if let Some(application_page) = ApplicationPage::from_page_name(&page_name) {
                page_sender.input(PageNavigationInput::PageShown(application_page));
            }
        }),
    );
    let export_sender = sender.clone();
    register_window_action(
        window_root,
        RelmAction::<ExportHistoryAction>::new_stateless(move |_action| {
            export_sender.input(PageNavigationInput::HistoryExportRequested);
        }),
    );
    let clear_sender = sender.clone();
    register_window_action(
        window_root,
        RelmAction::<ClearHistoryAction>::new_stateless(move |_action| {
            clear_sender.input(PageNavigationInput::HistoryClearRequested);
        }),
    );
    let help_sender = sender.clone();
    register_window_action(
        window_root,
        RelmAction::<HelpAction>::new_stateless(move |_action| {
            help_sender.input(PageNavigationInput::HelpRequested);
        }),
    );
    let quick_scan_sender = sender.clone();
    register_application_action(RelmAction::<QuickScanAction>::new_stateless(
        move |_action| {
            quick_scan_sender.input(PageNavigationInput::QuickScanRequested);
        },
    ));
    let update_sender = sender.clone();
    register_application_action(RelmAction::<UpdateDefinitionsAction>::new_stateless(
        move |_action| update_sender.input(PageNavigationInput::SignatureUpdateRequested),
    ));
    let scan_paths_sender = sender.clone();
    register_application_action(RelmAction::<ScanPathsAction>::new_with_target_value(
        move |_action, forwarded_paths: Vec<Vec<u8>>| {
            scan_paths_sender.input(PageNavigationInput::ScanPathsForwarded(paths_from_bytes(
                forwarded_paths,
            )));
        },
    ));
    let detections_sender = sender.clone();
    register_application_action(RelmAction::<OpenDetectionsAction>::new_stateless(
        move |_action| detections_sender.input(PageNavigationInput::DetectionsListRequested),
    ));
    let detection_sender = sender.clone();
    register_application_action(RelmAction::<OpenDetectionAction>::new_with_target_value(
        move |_action, path_bytes: Vec<u8>| {
            if let Some(detected_path) = paths_from_bytes(vec![path_bytes]).pop() {
                detection_sender.input(PageNavigationInput::DetectionRequestedForFile(
                    detected_path,
                ));
            }
        },
    ));
    ALL_APPLICATION_PAGES
        .into_iter()
        .for_each(|application_page| {
            relm4::main_application().set_accels_for_action(
                &format!("win.show-page::{}", application_page.page_name()),
                application_page.keyboard_accelerators(),
            );
        });
}

impl PageNavigation {
    fn refresh_area_summaries(&mut self) {
        let message_catalog = Rc::clone(&self.message_catalog);
        let moment_formatters = Rc::clone(&self.moment_formatters);
        let GatheredEvidence::Gathered {
            protection_evidence,
            gathered_at,
        } = &self.gathered_evidence
        else {
            return;
        };
        let evidence_summaries = evidence_area_summaries(
            &message_catalog,
            protection_evidence,
            &moment_formatters,
            *gathered_at,
            &glib::home_dir().to_string_lossy(),
        );
        self.show_area_summaries(evidence_summaries);
    }

    fn show_area_summaries(
        &mut self,
        reported_summaries: impl IntoIterator<Item = SidebarAreaSummary>,
    ) {
        self.area_summaries =
            with_reported_summaries(std::mem::take(&mut self.area_summaries), reported_summaries);
        self.sidebar_column
            .emit(SidebarNavigationColumnInput::AreaSummariesChanged(
                self.area_summaries.clone(),
            ));
        match area_report_progress(&self.area_summaries) {
            AreaReportProgress::EveryAreaReported => self.apply_start_page_choice(),
            AreaReportProgress::AreasAwaited => {}
        }
    }

    fn select_visible_page(&mut self, application_page: ApplicationPage) {
        self.visible_page = application_page;
        self.sidebar_column
            .emit(SidebarNavigationColumnInput::SelectedPageChanged(
                application_page,
            ));
    }

    fn apply_start_page_choice(&mut self) {
        let StartPageTransition {
            shown_page,
            next_state,
        } = start_page_after_evidence(
            self.start_page_state,
            self.visible_page,
            &self.area_summaries,
        );
        self.select_visible_page(shown_page);
        self.start_page_state = next_state;
    }

    fn advance_evidence_refresh(
        &mut self,
        refresh_trigger: EvidenceRefreshTrigger,
        sender: &ComponentSender<Self>,
    ) {
        let sandbox_kind = self.sandbox_kind;
        let EvidenceRefreshTransition {
            next_refresh,
            gathering_start,
        } = self.evidence_refresh.after_trigger(refresh_trigger);
        self.evidence_refresh = next_refresh;
        self.signature_sources_page
            .emit(SignatureSourcesPageInput::EvidenceRefreshChanged(
                next_refresh,
            ));
        self.database_updates_page
            .emit(DatabaseUpdatesPageInput::EvidenceRefreshChanged(
                next_refresh,
            ));
        self.scan_engine_page
            .emit(ScanEnginePageInput::EvidenceRefreshChanged(next_refresh));
        self.on_access_page
            .emit(OnAccessPageInput::EvidenceRefreshChanged(next_refresh));
        self.scheduled_scans_page
            .emit(ScheduledScansPageInput::EvidenceRefreshChanged(
                next_refresh,
            ));
        self.detections_page
            .emit(BackgroundDetectionsPageInput::EvidenceRefreshChanged(
                next_refresh,
            ));
        self.trusted_detections_page
            .emit(TrustedDetectionsPageInput::EvidenceRefreshChanged(
                next_refresh,
            ));
        match gathering_start {
            GatheringStart::StartGathering => {
                let lazaret_schedule_enabled = lazaret_schedule_is_enabled();
                let system_bus = self.system_bus.clone();
                let user_bus = self.user_bus.clone();
                sender.oneshot_command(async move {
                    let protection_evidence = Box::new(
                        gather_protection_evidence(
                            &user_bus,
                            &system_bus,
                            sandbox_kind,
                            lazaret_schedule_enabled,
                        )
                        .await,
                    );
                    PageNavigationCommand::EvidenceGathered {
                        protection_evidence,
                        gathered_at: Timestamp::now(),
                    }
                });
            }
            GatheringStart::KeepWaiting => {}
        }
    }

    fn publish_scan_progress(&self) {
        self.status_publisher
            .publish(StatusUpdate::ScanProgressChanged(published_scan_progress(
                self.manual_scan_progress,
                self.scheduled_scan_activity,
            )));
    }

    fn show_plain_toast(&self, toast_text: String) {
        self.toaster.add_toast(
            adw::Toast::builder()
                .title(toast_text)
                .use_markup(false)
                .build(),
        );
    }

    fn reload_every_history(&self) {
        self.scan_page.emit(ScanPageInput::HistoryReloadRequested);
        self.database_updates_page
            .emit(DatabaseUpdatesPageInput::HistoryReloadRequested);
        self.scheduled_scans_page
            .emit(ScheduledScansPageInput::HistoryReloadRequested);
        self.removable_drives_page
            .emit(RemovableDrivesPageInput::HistoryReloadRequested);
    }

    fn show_page(&mut self, application_page: ApplicationPage) {
        self.select_visible_page(application_page);
        self.start_page_state = StartPageState::UserNavigated;
        self.shows_content_when_narrow = true;
    }

    fn apply_scan_slot_event(&mut self, slot_event: ScanSlotEvent) -> ScanSlotReply {
        let previous_activity = self.scan_slot.device_scan_activity();
        let ScanSlotTransition {
            next_slot,
            slot_reply,
        } = self.scan_slot.after_event(slot_event);
        self.scan_slot = next_slot;
        match slot_reply {
            ScanSlotReply::DeviceScanGranted => self
                .removable_drives_page
                .emit(RemovableDrivesPageInput::ScanSlotGranted),
            ScanSlotReply::DeviceScanRefused => self
                .removable_drives_page
                .emit(RemovableDrivesPageInput::ScanSlotRefused),
            ScanSlotReply::DeviceScanRevoked => self
                .removable_drives_page
                .emit(RemovableDrivesPageInput::ScanSlotRevoked),
            ScanSlotReply::NoReplyNeeded => {}
        }
        let next_activity = next_slot.device_scan_activity();
        if next_activity != previous_activity {
            self.scan_page
                .emit(ScanPageInput::DeviceScanActivityChanged(next_activity));
        }
        slot_reply
    }
}

#[relm4::component(pub)]
impl Component for PageNavigation {
    type Init = PageNavigationInit;
    type Input = PageNavigationInput;
    type Output = PageNavigationOutput;
    type CommandOutput = PageNavigationCommand;

    view! {
        adw::BreakpointBin {
            set_width_request: 360,
            set_height_request: 500,
            add_breakpoint: narrow_layout_breakpoint(&split_view),

            #[wrap(Some)]
            #[local_ref]
            set_child = page_toast_overlay -> adw::ToastOverlay {
                #[name = "split_view"]
                adw::NavigationSplitView {
                    set_sidebar_width_fraction: 0.22,
                    #[watch]
                    #[block_signal(narrow_content_handler)]
                    set_show_content: model.shows_content_when_narrow,
                    connect_show_content_notify[sender] => move |split_view| {
                        sender.input(PageNavigationInput::NarrowContentToggled(split_view.shows_content()));
                    } @narrow_content_handler,

                    set_sidebar: Some(model.sidebar_column.widget()),

                    #[wrap(Some)]
                    set_content = &adw::NavigationPage {
                        #[watch]
                        set_title: &model.visible_page.page_title(&model.message_catalog),

                        #[name = "page_stack"]
                        gtk::Stack {

                            add_titled[Some(ApplicationPage::Detections.page_name()), &ApplicationPage::Detections.page_title(&model.message_catalog)] = &adw::NavigationView {
                                add: &page_root(&model.message_catalog, ApplicationPage::Detections, model.detections_page.widget()),
                            },
                            add_titled[Some(ApplicationPage::ManualScan.page_name()), &ApplicationPage::ManualScan.page_title(&model.message_catalog)] = &adw::NavigationView {
                                add: &page_root(&model.message_catalog, ApplicationPage::ManualScan, model.scan_page.widget()),
                            },
                            add_titled[Some(ApplicationPage::RemovableDrives.page_name()), &ApplicationPage::RemovableDrives.page_title(&model.message_catalog)] = &adw::NavigationView {
                                add: &page_root(&model.message_catalog, ApplicationPage::RemovableDrives, model.removable_drives_page.widget()),
                            },
                            add_titled[Some(ApplicationPage::Quarantine.page_name()), &ApplicationPage::Quarantine.page_title(&model.message_catalog)] = &adw::NavigationView {
                                add: &page_root(&model.message_catalog, ApplicationPage::Quarantine, model.quarantine_page.widget()),
                            },
                            add_titled[Some(ApplicationPage::TrustedDetections.page_name()), &ApplicationPage::TrustedDetections.page_title(&model.message_catalog)] = &adw::NavigationView {
                                add: &page_root(&model.message_catalog, ApplicationPage::TrustedDetections, model.trusted_detections_page.widget()),
                            },
                            add_titled[Some(ApplicationPage::SentSamples.page_name()), &ApplicationPage::SentSamples.page_title(&model.message_catalog)] = &adw::NavigationView {
                                add: &page_root(&model.message_catalog, ApplicationPage::SentSamples, model.sent_samples_page.widget()),
                            },
                            add_titled[Some(ApplicationPage::SignatureSources.page_name()), &ApplicationPage::SignatureSources.page_title(&model.message_catalog)] = &adw::NavigationView {
                                add: &page_root(&model.message_catalog, ApplicationPage::SignatureSources, model.signature_sources_page.widget()),
                            },
                            add_titled[Some(ApplicationPage::DatabaseUpdates.page_name()), &ApplicationPage::DatabaseUpdates.page_title(&model.message_catalog)] = &adw::NavigationView {
                                add: &page_root(&model.message_catalog, ApplicationPage::DatabaseUpdates, model.database_updates_page.widget()),
                            },
                            add_titled[Some(ApplicationPage::ScanEngine.page_name()), &ApplicationPage::ScanEngine.page_title(&model.message_catalog)] = &adw::NavigationView {
                                add: &page_root(&model.message_catalog, ApplicationPage::ScanEngine, model.scan_engine_page.widget()),
                            },
                            add_titled[Some(ApplicationPage::OnAccessScanning.page_name()), &ApplicationPage::OnAccessScanning.page_title(&model.message_catalog)] = &adw::NavigationView {
                                add: &page_root(&model.message_catalog, ApplicationPage::OnAccessScanning, model.on_access_page.widget()),
                            },
                            add_titled[Some(ApplicationPage::ScheduledScans.page_name()), &ApplicationPage::ScheduledScans.page_title(&model.message_catalog)] = &adw::NavigationView {
                                add: &page_root(&model.message_catalog, ApplicationPage::ScheduledScans, model.scheduled_scans_page.widget()),
                            },

                            #[watch]
                            #[block_signal(visible_page_handler)]
                            set_visible_child_name: model.visible_page.page_name(),
                            connect_visible_child_name_notify[sender] => move |changed_stack| {
                                if let Some(application_page) = changed_stack
                                    .visible_child_name()
                                    .and_then(|page_name| ApplicationPage::from_page_name(&page_name))
                                {
                                    sender.input(PageNavigationInput::PageShown(application_page));
                                }
                            } @visible_page_handler,
                        },
                    },
                },
            },
        }
    }

    fn init(
        navigation_init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let message_catalog = navigation_init.message_catalog;
        let moment_formatters = navigation_init.moment_formatters;
        let sandbox_kind = navigation_init.sandbox_kind;
        let system_bus = navigation_init.system_bus;
        let user_bus = navigation_init.user_bus;
        let quarantine_vault = navigation_init.quarantine_vault;
        let data_directory = navigation_init.data_directory;
        let activity_history =
            ActivityHistory::at_database_path(lazaret_database_path(&data_directory));
        let quarantine_page = QuarantineEntriesPage::builder()
            .launch(QuarantineEntriesPageInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                sandbox_kind,
                quarantine_vault: quarantine_vault.clone(),
                activity_history: activity_history.clone(),
            })
            .forward(
                sender.input_sender(),
                |quarantine_output| match quarantine_output {
                    QuarantineEntriesPageOutput::EntriesReloaded => {
                        PageNavigationInput::QuarantineEntriesReloaded
                    }
                    QuarantineEntriesPageOutput::AreaSummaryChanged(area_summary) => {
                        reported_area_summary(ApplicationPage::Quarantine, area_summary)
                    }
                    QuarantineEntriesPageOutput::SubmissionsChanged => {
                        PageNavigationInput::SubmissionsChanged
                    }
                    QuarantineEntriesPageOutput::ClamavReportConfirmed(report_request) => {
                        PageNavigationInput::ClamavReportConfirmed(report_request)
                    }
                    QuarantineEntriesPageOutput::SubmissionRequested { entry_id } => {
                        PageNavigationInput::EntrySubmissionRequested { entry_id }
                    }
                },
            );
        let scan_page = ScanPage::builder()
            .launch(ScanPageInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                sandbox_kind,
                quarantine_vault: quarantine_vault.clone(),
                activity_history: activity_history.clone(),
                profile_store: ScanProfileStore::at_path(
                    application_config_directory().join("profiles.json"),
                    glib::user_special_dir(glib::UserDirectory::Downloads)
                        .unwrap_or_else(|| glib::home_dir().join("Downloads"))
                        .to_string_lossy()
                        .into_owned(),
                ),
                file_list_directory: data_directory.clone(),
            })
            .forward(sender.input_sender(), forwarded_scan_output);
        let removable_drives_page = RemovableDrivesPage::builder()
            .launch(RemovableDrivesPageInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                sandbox_kind,
                quarantine_vault: quarantine_vault.clone(),
                activity_history: activity_history.clone(),
                file_list_directory: data_directory,
            })
            .forward(sender.input_sender(), forwarded_removable_drives_output);
        let database_updates_page = DatabaseUpdatesPage::builder()
            .launch(DatabaseUpdatesPageInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                activity_history: activity_history.clone(),
                sandbox_kind,
                system_bus: system_bus.clone(),
            })
            .forward(sender.input_sender(), forwarded_database_updates_output);
        let scan_engine_page = ScanEnginePage::builder()
            .launch(ScanEnginePageInit {
                message_catalog: Rc::clone(&message_catalog),
                sandbox_kind,
                moment_formatters: Rc::clone(&moment_formatters),
            })
            .forward(sender.input_sender(), forwarded_scan_engine_output);
        let on_access_page = OnAccessPage::builder()
            .launch(OnAccessPageInit {
                message_catalog: Rc::clone(&message_catalog),
                sandbox_kind,
                moment_formatters: Rc::clone(&moment_formatters),
            })
            .forward(sender.input_sender(), forwarded_on_access_output);
        let scheduled_scans_page = ScheduledScansPage::builder()
            .launch(ScheduledScansPageInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                activity_history: activity_history.clone(),
                sandbox_kind,
                system_bus: system_bus.clone(),
                user_bus: user_bus.clone(),
            })
            .forward(sender.input_sender(), forwarded_scheduled_scans_output);
        let sent_samples_page = SentSamplesPage::builder()
            .launch(SentSamplesPageInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                sandbox_kind,
                activity_history: activity_history.clone(),
                quarantine_vault: quarantine_vault.clone(),
            })
            .forward(sender.input_sender(), forwarded_sent_samples_output);
        let detections_page = BackgroundDetectionsPage::builder()
            .launch(BackgroundDetectionsPageInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                sandbox_kind,
                activity_history: activity_history.clone(),
                quarantine_vault,
            })
            .forward(sender.input_sender(), forwarded_detections_output);
        let trusted_detections_page = TrustedDetectionsPage::builder()
            .launch(TrustedDetectionsPageInit {
                message_catalog: Rc::clone(&message_catalog),
                sandbox_kind,
                moment_formatters: Rc::clone(&moment_formatters),
            })
            .forward(sender.input_sender(), forwarded_trusted_detections_output);
        let signature_sources_page = SignatureSourcesPage::builder()
            .launch(SignatureSourcesPageInit {
                sandbox_kind,
                message_catalog: Rc::clone(&message_catalog),
            })
            .forward(sender.input_sender(), forwarded_signature_sources_output);
        let StartPageTransition {
            shown_page: initial_page,
            next_state: initial_start_state,
        } = initial_start_page(navigation_init.startup_page);
        let StatusUpdateChannel {
            status_publisher,
            pending_updates,
        } = StatusUpdateChannel::default();
        let publication_bus = user_bus.clone();
        sender.command(move |_no_command_output, shutdown| {
            shutdown
                .register(pending_updates.publish_on(publication_bus))
                .drop_on_shutdown()
        });
        let mut model = Self {
            message_catalog: Rc::clone(&message_catalog),
            moment_formatters,
            sandbox_kind,
            visible_page: initial_page,
            sidebar_column: SidebarNavigationColumn::builder()
                .launch(SidebarNavigationColumnInit {
                    selected_page: initial_page,
                    message_catalog: Rc::clone(&message_catalog),
                })
                .detach(),
            start_page_state: initial_start_state,
            shows_content_when_narrow: false,
            scan_page,
            removable_drives_page,
            scan_slot: ScanSlot::SlotFree,
            toaster: Toaster::default(),
            quarantine_page,
            activity_history,
            signature_sources_page,
            database_updates_page,
            scan_engine_page,
            on_access_page,
            scheduled_scans_page,
            detections_page,
            trusted_detections_page,
            sent_samples_page,
            evidence_refresh: EvidenceRefresh::NothingRunning,
            gathered_evidence: GatheredEvidence::NotGatheredYet,
            area_summaries: Vec::new(),
            status_publisher,
            manual_scan_progress: ManualScanProgress::ManualScanIdle,
            scheduled_scan_activity: UnitActivity::UnitInactive,
            _unit_watch: run_stream(
                &sender,
                watched_unit_changes(system_bus.clone(), &WATCHED_SERVICE_UNITS)
                    .map(|()| PageNavigationCommand::WatchedUnitChanged),
            ),
            _scheduled_scan_watch: run_stream(
                &sender,
                user_service_activity_changes(user_bus.clone(), SCHEDULED_SCAN_SERVICE_UNIT)
                    .map(PageNavigationCommand::ScheduledScanActivityChanged),
            ),
            system_bus,
            user_bus,
        };
        model.advance_evidence_refresh(EvidenceRefreshTrigger::RefreshRequested, &sender);
        let page_toast_overlay = model.toaster.overlay_widget();
        let widgets = view_output!();
        register_page_actions(&navigation_init.window_root, &sender);
        if !navigation_init.startup_scan_targets.is_empty() {
            sender.input(PageNavigationInput::ScanTargetsReceived(
                navigation_init.startup_scan_targets,
            ));
        }
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        navigation_input: PageNavigationInput,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        match navigation_input {
            PageNavigationInput::PageShown(application_page) => self.show_page(application_page),
            PageNavigationInput::NarrowContentToggled(shows_content) => {
                self.shows_content_when_narrow = shows_content;
            }
            PageNavigationInput::QuickScanRequested => {
                self.show_page(ApplicationPage::ManualScan);
                self.scan_page.emit(ScanPageInput::QuickScanRequested);
            }
            PageNavigationInput::SignatureUpdateRequested => {
                self.show_page(ApplicationPage::DatabaseUpdates);
                self.database_updates_page
                    .emit(DatabaseUpdatesPageInput::SignatureUpdateRequested);
            }
            PageNavigationInput::ScanTargetsReceived(scan_targets) => {
                self.show_page(ApplicationPage::ManualScan);
                self.scan_page
                    .emit(ScanPageInput::ScanTargetsChosen(scan_targets));
            }
            PageNavigationInput::ScanPathsForwarded(scan_targets) => {
                let _window_closed = sender.output(PageNavigationOutput::WindowPresentRequested);
                sender.input(PageNavigationInput::ScanTargetsReceived(scan_targets));
            }
            PageNavigationInput::DetectionsListRequested => {
                self.detections_page
                    .emit(BackgroundDetectionsPageInput::BackToListRequested);
                self.show_page(ApplicationPage::Detections);
                let _window_closed = sender.output(PageNavigationOutput::WindowPresentRequested);
            }
            PageNavigationInput::DetectionRequestedForFile(detected_path) => {
                self.show_page(ApplicationPage::Detections);
                let _window_closed = sender.output(PageNavigationOutput::WindowPresentRequested);
                self.detections_page
                    .emit(BackgroundDetectionsPageInput::IncidentRequestedForFile(
                        detected_path,
                    ));
            }
            PageNavigationInput::QuarantineEntriesChanged => {
                self.quarantine_page
                    .emit(QuarantineEntriesPageInput::ReloadEntriesRequested);
                self.sent_samples_page
                    .emit(SentSamplesPageInput::QuarantineEntriesChanged);
            }
            PageNavigationInput::SignaturesUpdated => {
                self.quarantine_page
                    .emit(QuarantineEntriesPageInput::RecheckAllRequested);
            }
            PageNavigationInput::ActivityRecorded => {
                self.scheduled_scans_page
                    .emit(ScheduledScansPageInput::HistoryReloadRequested);
                self.removable_drives_page
                    .emit(RemovableDrivesPageInput::HistoryReloadRequested);
            }
            PageNavigationInput::QuarantineEntriesReloaded => {
                self.sent_samples_page
                    .emit(SentSamplesPageInput::QuarantineEntriesChanged);
            }
            PageNavigationInput::AreaSummaryReported(sidebar_summary) => {
                self.show_area_summaries([sidebar_summary]);
            }
            PageNavigationInput::UnresolvedDetectionsChanged(unresolved_detections) => {
                self.status_publisher
                    .publish(StatusUpdate::UnresolvedDetectionsCounted(
                        published_detection_count(unresolved_detections),
                    ));
                let _window_closed = sender.output(
                    PageNavigationOutput::UnresolvedDetectionsChanged(unresolved_detections),
                );
            }
            PageNavigationInput::LatestDetectionChanged(latest_detection) => {
                self.status_publisher
                    .publish(StatusUpdate::LatestDetectionFound(LatestDetection::from(
                        &latest_detection,
                    )));
            }
            PageNavigationInput::EvidenceRefreshRequested => {
                self.advance_evidence_refresh(EvidenceRefreshTrigger::RefreshRequested, &sender);
            }
            PageNavigationInput::ManualScanProgressChanged(scan_progress) => {
                self.manual_scan_progress = scan_progress;
                self.publish_scan_progress();
            }
            PageNavigationInput::ManualScanActivityChanged(scan_activity) => {
                let _slot_reply = self.apply_scan_slot_event(match scan_activity {
                    PageScanActivity::PageScanActive => ScanSlotEvent::ManualScanStarted,
                    PageScanActivity::PageScanIdle => ScanSlotEvent::ManualScanEnded,
                });
            }
            PageNavigationInput::DeviceScanSlotRequested { drive_name } => {
                let slot_reply = self.apply_scan_slot_event(ScanSlotEvent::DeviceScanRequested);
                if slot_reply == ScanSlotReply::DeviceScanGranted
                    && self.visible_page != ApplicationPage::RemovableDrives
                {
                    self.toaster
                        .add_toast(device_scan_started_toast(&message_catalog, &drive_name));
                }
            }
            PageNavigationInput::DeviceScanEnded => {
                let _slot_reply = self.apply_scan_slot_event(ScanSlotEvent::DeviceScanEnded);
            }
            PageNavigationInput::SubmissionsChanged => {
                self.sent_samples_page
                    .emit(SentSamplesPageInput::SubmissionsChanged);
            }
            PageNavigationInput::EntrySubmissionRequested { entry_id } => {
                self.show_page(ApplicationPage::SentSamples);
                self.sent_samples_page
                    .emit(SentSamplesPageInput::EntrySubmissionRequested { entry_id });
            }
            PageNavigationInput::ClamavReportConfirmed(report_request) => {
                self.sent_samples_page
                    .emit(SentSamplesPageInput::ClamavReportConfirmed(report_request));
            }
            PageNavigationInput::UploadNoticeReceived(notice_text) => {
                self.show_plain_toast(notice_text);
            }
            PageNavigationInput::HistoryExportRequested => {
                deliver_local_outcome(
                    sender.input_sender().clone(),
                    alert_choice(
                        history_export_dialog(&message_catalog),
                        root.clone().upcast(),
                    ),
                    |export_choice| match export_choice {
                        HistoryExportChoice::FormatChosen(export_format) => Some(
                            PageNavigationInput::HistoryExportFormatChosen(export_format),
                        ),
                        HistoryExportChoice::ExportDismissed => None,
                    },
                );
            }
            PageNavigationInput::HistoryExportFormatChosen(export_format) => {
                let activity_history = self.activity_history.clone();
                sender.oneshot_command(async move {
                    PageNavigationCommand::HistoryLoadedForExport {
                        export_format,
                        load_outcome: activity_history.list_recent_entries().await,
                    }
                });
            }
            PageNavigationInput::HistoryClearRequested => {
                deliver_local_outcome(
                    sender.input_sender().clone(),
                    alert_choice(
                        clear_history_dialog(&message_catalog),
                        root.clone().upcast(),
                    ),
                    |clear_choice| match clear_choice {
                        ClearHistoryChoice::ClearAllChosen => {
                            Some(PageNavigationInput::HistoryClearConfirmed)
                        }
                        ClearHistoryChoice::ClearCancelled => None,
                    },
                );
            }
            PageNavigationInput::HistoryClearConfirmed => {
                let activity_history = self.activity_history.clone();
                sender.oneshot_command(async move {
                    PageNavigationCommand::HistoryCleared(
                        activity_history.clear_all_entries().await,
                    )
                });
            }
            PageNavigationInput::HelpRequested => {
                let failure_sender = sender.clone();
                let parent_window = root.root().and_downcast::<gtk::Window>();
                gtk::UriLauncher::new(&page_help_url(self.visible_page)).launch(
                    parent_window.as_ref(),
                    gtk::gio::Cancellable::NONE,
                    move |launch_outcome| {
                        if let Err(launch_failure) = launch_outcome {
                            failure_sender
                                .input(PageNavigationInput::HelpOpenFailed(launch_failure));
                        }
                    },
                );
            }
            PageNavigationInput::HelpOpenFailed(launch_failure) => {
                self.show_plain_toast(translated_messages::window::help_not_opened(
                    &message_catalog,
                    launch_failure.to_string(),
                ));
            }
            PageNavigationInput::QuarantinedFileSubmissionRequested(original_path) => {
                self.show_page(ApplicationPage::SentSamples);
                self.sent_samples_page.emit(
                    SentSamplesPageInput::QuarantinedFileSubmissionRequested { original_path },
                );
            }
        }
    }

    fn update_cmd(
        &mut self,
        navigation_command: PageNavigationCommand,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        match navigation_command {
            PageNavigationCommand::EvidenceGathered {
                protection_evidence,
                gathered_at,
            } => {
                self.gathered_evidence = GatheredEvidence::Gathered {
                    protection_evidence,
                    gathered_at,
                };
                self.refresh_area_summaries();
                self.signature_sources_page
                    .emit(SignatureSourcesPageInput::EvidenceGathered(
                        self.gathered_evidence.clone(),
                    ));
                self.database_updates_page
                    .emit(DatabaseUpdatesPageInput::EvidenceGathered(
                        self.gathered_evidence.clone(),
                    ));
                self.scan_engine_page
                    .emit(ScanEnginePageInput::EvidenceGathered(
                        self.gathered_evidence.clone(),
                    ));
                self.on_access_page
                    .emit(OnAccessPageInput::EvidenceGathered(
                        self.gathered_evidence.clone(),
                    ));
                self.scheduled_scans_page
                    .emit(ScheduledScansPageInput::EvidenceGathered(
                        self.gathered_evidence.clone(),
                    ));
                self.detections_page
                    .emit(BackgroundDetectionsPageInput::EvidenceGathered(
                        self.gathered_evidence.clone(),
                    ));
                self.trusted_detections_page
                    .emit(TrustedDetectionsPageInput::EvidenceGathered(
                        self.gathered_evidence.clone(),
                    ));
                if let GatheredEvidence::Gathered {
                    protection_evidence,
                    gathered_at,
                } = &self.gathered_evidence
                {
                    self.status_publisher
                        .publish(StatusUpdate::ProtectionStateGathered(
                            ProtectionState::from(protection_evidence.as_ref()),
                        ));
                    self.status_publisher
                        .publish(StatusUpdate::SignatureFreshnessChecked(
                            signature_freshness(
                                &protection_evidence.signature_evidence,
                                *gathered_at,
                            ),
                        ));
                    let online_service_access = protection_evidence.online_service_access.clone();
                    self.quarantine_page
                        .emit(QuarantineEntriesPageInput::ServiceAccessChanged(
                            online_service_access.clone(),
                        ));
                    self.sent_samples_page
                        .emit(SentSamplesPageInput::ServiceAccessChanged(
                            online_service_access,
                        ));
                }
                self.advance_evidence_refresh(EvidenceRefreshTrigger::GatheringFinished, &sender);
            }
            PageNavigationCommand::WatchedUnitChanged => {
                self.advance_evidence_refresh(EvidenceRefreshTrigger::WatchedUnitChanged, &sender);
            }
            PageNavigationCommand::ScheduledScanActivityChanged(Ok(scheduled_scan_activity)) => {
                self.scheduled_scan_activity = scheduled_scan_activity;
                self.publish_scan_progress();
            }
            PageNavigationCommand::ScheduledScanActivityChanged(Err(watch_failure)) => {
                log_failure_to_journal("watching the scheduled scan failed", &watch_failure);
            }
            PageNavigationCommand::HistoryLoadedForExport {
                export_format,
                load_outcome,
            } => match load_outcome
                .map_err(|load_failure| describe_history_failure(&message_catalog, &load_failure))
                .and_then(|activity_entries| {
                    exported_history_file(&message_catalog, export_format, &activity_entries)
                        .map_err(|json_failure| json_failure.to_string())
                }) {
                Ok(history_file) => deliver_local_outcome(
                    sender.command_sender().clone(),
                    exported_text(
                        Rc::clone(&message_catalog),
                        history_file.suggested_name.to_owned(),
                        history_file.exported_text,
                    ),
                    |export_outcome| {
                        Some(PageNavigationCommand::HistoryExportFinished(export_outcome))
                    },
                ),
                Err(failure_text) => {
                    self.show_plain_toast(translated_messages::window::not_export_history_toast(
                        &message_catalog,
                        &failure_text,
                    ))
                }
            },
            PageNavigationCommand::HistoryExportFinished(TextExportOutcome::TextSaved) => {
                self.show_plain_toast(translated_messages::window::history_export_finished(
                    &message_catalog,
                ));
            }
            PageNavigationCommand::HistoryExportFinished(TextExportOutcome::ExportCancelled) => {}
            PageNavigationCommand::HistoryExportFinished(TextExportOutcome::ExportFailed(
                export_failure,
            )) => self.show_plain_toast(describe_export_failure(&message_catalog, &export_failure)),
            PageNavigationCommand::HistoryCleared(Ok(())) => {
                self.show_plain_toast(translated_messages::window::history_cleared(
                    &message_catalog,
                ));
                self.reload_every_history();
            }
            PageNavigationCommand::HistoryCleared(Err(clear_failure)) => {
                log_failure_to_journal("clearing the history failed", &clear_failure);
                self.show_plain_toast(translated_messages::window::not_clear_history_toast(
                    &message_catalog,
                    describe_history_failure(&message_catalog, &clear_failure),
                ));
            }
        }
    }
}

#[cfg(test)]
mod page_navigation_tests {
    use super::*;
    use crate::host_services::clamav_programs::clamav_report_submission::{
        ClamavReport, ClamavReportKind, ReporterContact, SubmittedContent,
    };

    fn false_positive_request() -> ClamavReportRequest {
        ClamavReportRequest {
            clamav_report: ClamavReport {
                reporter_contact: ReporterContact {
                    reporter_name: "Alex Doe".to_owned(),
                    reporter_email: "alex@example.org".to_owned(),
                },
                report_kind: ClamavReportKind::FalsePositive {
                    detection_name: "Win.Trojan.Agent".to_owned(),
                },
            },
            submitted_content: SubmittedContent::QuarantinedEntry { entry_id: 7 },
        }
    }

    #[test]
    fn scan_result_reports_go_to_the_sent_samples_page_that_guards_uploads() {
        assert!(matches!(
            forwarded_scan_output(ScanPageOutput::ClamavReportConfirmed(false_positive_request())),
            PageNavigationInput::ClamavReportConfirmed(report_request)
                if report_request == false_positive_request()
        ));
        assert!(matches!(
            forwarded_removable_drives_output(RemovableDrivesPageOutput::ClamavReportConfirmed(
                false_positive_request()
            )),
            PageNavigationInput::ClamavReportConfirmed(report_request)
                if report_request == false_positive_request()
        ));
    }

    #[test]
    fn upload_notices_reach_the_window_toasts() {
        assert!(matches!(
            forwarded_sent_samples_output(SentSamplesPageOutput::UploadNoticeReady(
                "Already being sent".to_owned()
            )),
            PageNavigationInput::UploadNoticeReceived(notice_text)
                if notice_text == "Already being sent"
        ));
    }
}

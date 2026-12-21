use std::rc::Rc;

use relm4::{ComponentParts, ComponentSender, adw, adw::prelude::*, gtk, prelude::Component};

use crate::{
    application_window::{
        application_pages::ApplicationPage, protection_evidence_refresh::GatheredEvidence,
    },
    host_services::{
        desktop::locale_formatting::MomentFormatters,
        protection_evidence::host_protection_evidence::{
            ScanServiceEvidence, scan_service_evidence,
        },
        systemd_bus::host_systemd_units::{
            SystemBusAccess, UnitStartOutcome, service_unit_snapshot, signal_system_unit,
            start_system_unit,
        },
    },
    scans::system_scan_section::system_scan_control::{
        SystemScanControl, SystemScanStart, SystemScanStop, scan_found_threats,
        unit_run_toast_text, unit_stop_toast_text,
    },
    translated_messages,
    translated_messages::MessageCatalog,
};

pub struct SystemScanSectionInit {
    pub message_catalog: Rc<MessageCatalog>,
    pub moment_formatters: Rc<MomentFormatters>,
    pub system_bus: SystemBusAccess,
}

pub struct SystemScanSection {
    message_catalog: Rc<MessageCatalog>,
    moment_formatters: Rc<MomentFormatters>,
    system_bus: SystemBusAccess,
    system_scan_control: SystemScanControl,
}

#[derive(Debug)]
pub enum SystemScanSectionInput {
    EvidenceGathered(GatheredEvidence),
    RunRequested,
    StopRequested,
}

#[derive(Debug)]
pub enum SystemScanSectionOutput {
    EvidenceRefreshRequested,
    ToastPrepared(SystemScanToast),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SystemScanToast {
    PlainNotice { toast_title: String },
    ThreatsFound { toast_title: String },
}

#[derive(Debug)]
pub enum SystemScanSectionCommand {
    ScanFinished {
        start_outcome: UnitStartOutcome,
        scan_service: ScanServiceEvidence,
    },
    StopSent {
        stop_outcome: UnitStartOutcome,
    },
}

const FOUND_THREATS_TOAST_SECONDS: u32 = 10;

fn system_scan_toast(
    message_catalog: &MessageCatalog,
    start_outcome: &UnitStartOutcome,
    scan_service: &ScanServiceEvidence,
) -> SystemScanToast {
    let toast_title = unit_run_toast_text(message_catalog, start_outcome, scan_service);
    if scan_found_threats(start_outcome, scan_service) {
        SystemScanToast::ThreatsFound { toast_title }
    } else {
        SystemScanToast::PlainNotice { toast_title }
    }
}

impl SystemScanToast {
    pub fn shown_toast(self, message_catalog: &MessageCatalog) -> adw::Toast {
        match self {
            Self::PlainNotice { toast_title } => adw::Toast::builder()
                .title(toast_title)
                .use_markup(false)
                .build(),
            Self::ThreatsFound { toast_title } => adw::Toast::builder()
                .title(toast_title)
                .use_markup(false)
                .button_label(translated_messages::scans::review_button(message_catalog))
                .action_name("win.show-page")
                .action_target(&ApplicationPage::Detections.page_name().to_variant())
                .timeout(FOUND_THREATS_TOAST_SECONDS)
                .build(),
        }
    }
}

#[relm4::component(pub)]
impl Component for SystemScanSection {
    type Init = SystemScanSectionInit;
    type Input = SystemScanSectionInput;
    type Output = SystemScanSectionOutput;
    type CommandOutput = SystemScanSectionCommand;

    view! {
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,

            adw::PreferencesGroup {
                set_title: &translated_messages::scans::system_scan_title(&model.message_catalog),
                #[watch]
                set_description: Some(&gtk::glib::markup_escape_text(&model.system_scan_control.group_description(&model.message_catalog))),
                #[watch]
                set_visible: model.system_scan_control.shows_system_scan(),

                adw::ActionRow {
                    set_use_markup: false,
                    #[watch]
                    set_visible: model.system_scan_control.shows_run_status(),
                    #[watch]
                    set_title: &model.system_scan_control.run_status_title(&model.message_catalog),
                    #[watch]
                    set_subtitle: &model
                        .system_scan_control
                        .run_started_at()
                        .map(|started_at| translated_messages::scans::started_at(&model.message_catalog, model.moment_formatters.exact_moment_text(started_at)))
                        .unwrap_or_default(),

                    add_prefix = &adw::Spinner {
                        set_halign: gtk::Align::Center,
                        set_valign: gtk::Align::Center,
                    },

                    add_suffix = &gtk::Button {
                        set_label: &translated_messages::scans::stop_scan_label(&model.message_catalog),
                        set_tooltip_text: Some(&translated_messages::scans::stop_scan_tooltip(&model.message_catalog)),
                        set_valign: gtk::Align::Center,
                        add_css_class: "destructive-action",
                        #[watch]
                        set_sensitive: model.system_scan_control.accepts_stop(),
                        connect_clicked => SystemScanSectionInput::StopRequested,
                    },
                },

                adw::ActionRow {
                    set_use_markup: false,
                    set_title: &translated_messages::scans::folders_scanned_title(&model.message_catalog),
                    #[watch]
                    set_subtitle: &model.system_scan_control.scanned_folders_text(&model.message_catalog),

                    add_suffix = &gtk::Button {
                        set_label: &translated_messages::scans::run_now_label(&model.message_catalog),
                        set_valign: gtk::Align::Center,
                        #[watch]
                        set_sensitive: model.system_scan_control.accepts_run(),
                        connect_clicked => SystemScanSectionInput::RunRequested,
                    },
                },
            },
        }
    }

    fn init(
        SystemScanSectionInit {
            message_catalog,
            moment_formatters,
            system_bus,
        }: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = Self {
            message_catalog,
            moment_formatters,
            system_bus,
            system_scan_control: SystemScanControl::new(),
        };
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        section_input: SystemScanSectionInput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match section_input {
            SystemScanSectionInput::EvidenceGathered(GatheredEvidence::Gathered {
                protection_evidence,
                ..
            }) => {
                self.system_scan_control
                    .evidence_gathered(&protection_evidence);
            }
            SystemScanSectionInput::EvidenceGathered(GatheredEvidence::NotGatheredYet) => {}
            SystemScanSectionInput::RunRequested => {
                match self.system_scan_control.run_requested() {
                    SystemScanStart::StartServiceUnit { service_unit } => {
                        let system_bus = self.system_bus.clone();
                        sender.oneshot_command(async move {
                            let start_outcome = start_system_unit(&system_bus, service_unit).await;
                            SystemScanSectionCommand::ScanFinished {
                                start_outcome,
                                scan_service: scan_service_evidence(
                                    service_unit_snapshot(&system_bus, service_unit).await,
                                ),
                            }
                        });
                    }
                    SystemScanStart::NothingToStart => {}
                }
            }
            SystemScanSectionInput::StopRequested => {
                match self.system_scan_control.stop_requested() {
                    SystemScanStop::StopServiceUnit { service_unit } => {
                        let system_bus = self.system_bus.clone();
                        sender.oneshot_command(async move {
                            SystemScanSectionCommand::StopSent {
                                stop_outcome: signal_system_unit(
                                    &system_bus,
                                    service_unit,
                                    rustix::process::Signal::TERM.as_raw(),
                                )
                                .await,
                            }
                        });
                    }
                    SystemScanStop::NothingToStop => {}
                }
            }
        }
    }

    fn update_cmd(
        &mut self,
        section_command: SystemScanSectionCommand,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match section_command {
            SystemScanSectionCommand::ScanFinished {
                start_outcome,
                scan_service,
            } => {
                self.system_scan_control.run_finished();
                let _page_closed = sender.output(SystemScanSectionOutput::ToastPrepared(
                    system_scan_toast(&self.message_catalog, &start_outcome, &scan_service),
                ));
                let _page_closed = sender.output(SystemScanSectionOutput::EvidenceRefreshRequested);
            }
            SystemScanSectionCommand::StopSent { stop_outcome } => {
                if let Some(stop_failure_text) =
                    unit_stop_toast_text(&self.message_catalog, &stop_outcome)
                {
                    self.system_scan_control.stop_refused();
                    let _page_closed = sender.output(SystemScanSectionOutput::ToastPrepared(
                        SystemScanToast::PlainNotice {
                            toast_title: stop_failure_text,
                        },
                    ));
                }
            }
        }
    }
}

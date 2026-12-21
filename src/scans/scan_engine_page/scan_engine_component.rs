use std::rc::Rc;

use futures::StreamExt;
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller,
    abstractions::Toaster, adw, adw::prelude::*, gtk, prelude::FactoryVecDeque,
};

use crate::{
    application_window::protection_evidence_refresh::{
        EvidenceRefresh, EvidenceUpdate, GatheredEvidence,
    },
    host_services::{
        clamav_programs::distribution_install_guides::{
            DistributionFamily, detect_distribution_family,
        },
        desktop::{flatpak_sandbox::SandboxKind, locale_formatting::MomentFormatters},
    },
    scans::scan_engine_page::{
        clamd_socket_ownership::{ClamdSocketOwnership, inspect_clamd_socket_off_thread},
        daemon_log_reader::daemon_log_updates,
        scan_engine_presentation::{ScanEngineAction, scan_engine_steps},
        scan_engine_state::{ClamdSocketView, ScanEnginePageOutput},
    },
    shared_widgets::{
        engine_settings::engine_settings_sections::{
            EngineSettingsLayout, EngineSettingsNotice, EngineSettingsSections,
            EngineSettingsSectionsInit, EngineSettingsSectionsOutput, SettingsChangeFollowUp,
            engine_settings_notice_toast, settings_change_follow_up,
        },
        loading_indicators::{
            BUSY_PAGE_NAME, FirstLoad, IDLE_PAGE_NAME, LOADED_PAGE_NAME, LOADING_PAGE_NAME,
            busy_page_name, loading_status_page,
        },
        plain_toast::plain_text_toast,
        service_log::service_log_group::{
            ServiceLogGroup, ServiceLogGroupInit, ServiceLogGroupOutput,
        },
        step_timeline::{
            copied_command::copy_command_to_clipboard,
            timeline_step_contents::TimelineStepRowOutput,
            timeline_step_row::{TimelineStepRow, show_timeline_steps},
        },
        system_changes::{
            system_changes_group::{
                SystemChangesGroup, SystemChangesGroupInit, SystemChangesGroupInput,
            },
            system_changes_state::AuditTopic,
        },
    },
    translated_messages,
    translated_messages::MessageCatalog,
};

pub const SCAN_ENGINE_SETTINGS_LAYOUT: EngineSettingsLayout =
    EngineSettingsLayout::EngineWithDetection;

pub struct ScanEnginePage {
    pub message_catalog: Rc<MessageCatalog>,
    moment_formatters: Rc<MomentFormatters>,
    sandbox_kind: SandboxKind,
    toaster: Toaster,
    status_rows: FactoryVecDeque<TimelineStepRow<ScanEngineAction>>,
    distribution_family: DistributionFamily,
    evidence_refresh: EvidenceRefresh,
    gathered_evidence: GatheredEvidence,
    clamd_socket_view: ClamdSocketView,
    engine_settings_sections: Controller<EngineSettingsSections>,
    system_changes_group: Controller<SystemChangesGroup>,
    daemon_log_group: Controller<ServiceLogGroup>,
}

#[derive(Debug)]
pub enum ScanEnginePageInput {
    RefreshRequested,
    EvidenceRefreshChanged(EvidenceRefresh),
    EvidenceGathered(GatheredEvidence),
    SettingsNoticeReceived(EngineSettingsNotice),
    StepRequested(TimelineStepRowOutput<ScanEngineAction>),
    LogToastRequested(String),
}

impl From<EvidenceUpdate> for ScanEnginePageInput {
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
pub enum ScanEnginePageCommand {
    SocketInspected(ClamdSocketOwnership),
}

impl From<EngineSettingsSectionsOutput> for ScanEnginePageInput {
    fn from(settings_output: EngineSettingsSectionsOutput) -> Self {
        match settings_output {
            EngineSettingsSectionsOutput::ToastRequested(settings_notice) => {
                Self::SettingsNoticeReceived(settings_notice)
            }
        }
    }
}

impl From<ServiceLogGroupOutput> for ScanEnginePageInput {
    fn from(log_output: ServiceLogGroupOutput) -> Self {
        match log_output {
            ServiceLogGroupOutput::ToastRequested(toast_text) => {
                Self::LogToastRequested(toast_text)
            }
        }
    }
}

impl ScanEnginePage {
    const fn first_load(&self) -> FirstLoad {
        match self.gathered_evidence {
            GatheredEvidence::NotGatheredYet => FirstLoad::StillLoading,
            GatheredEvidence::Gathered { .. } => FirstLoad::LoadFinished,
        }
    }

    fn report_output(sender: &ComponentSender<Self>, page_output: ScanEnginePageOutput) {
        let _shell_closed = sender.output(page_output);
    }

    fn inspect_socket(sandbox_kind: SandboxKind, sender: &ComponentSender<Self>) {
        sender.oneshot_command(async move {
            ScanEnginePageCommand::SocketInspected(
                inspect_clamd_socket_off_thread(sandbox_kind).await,
            )
        });
    }

    fn show_status_steps(&mut self) {
        let message_catalog = Rc::clone(&self.message_catalog);
        let moment_formatters = Rc::clone(&self.moment_formatters);
        let GatheredEvidence::Gathered {
            protection_evidence,
            ..
        } = &self.gathered_evidence
        else {
            return;
        };
        show_timeline_steps(
            &message_catalog,
            &mut self.status_rows,
            scan_engine_steps(
                &message_catalog,
                &moment_formatters,
                protection_evidence,
                &self.clamd_socket_view,
                self.distribution_family,
            ),
        );
    }
}

pub struct ScanEnginePageInit {
    pub message_catalog: Rc<MessageCatalog>,
    pub sandbox_kind: SandboxKind,
    pub moment_formatters: Rc<MomentFormatters>,
}

#[relm4::component(pub)]
impl Component for ScanEnginePage {
    type Init = ScanEnginePageInit;
    type Input = ScanEnginePageInput;
    type Output = ScanEnginePageOutput;
    type CommandOutput = ScanEnginePageCommand;

    view! {
        adw::ToastOverlay {
            #[wrap(Some)]
            set_child = &adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {
                    pack_end = &gtk::Stack {
                        add_named[Some(IDLE_PAGE_NAME)] = &gtk::Button {
                            set_icon_name: "view-refresh-symbolic",
                            set_tooltip_text: Some(&translated_messages::scans::check_again_scan_tooltip(&model.message_catalog)),
                            connect_clicked => ScanEnginePageInput::RefreshRequested,
                        },
                        add_named[Some(BUSY_PAGE_NAME)] = &adw::Spinner {
                            set_halign: gtk::Align::Center,
                            set_valign: gtk::Align::Center,
                            set_tooltip_text: Some(&translated_messages::scans::checking_scan_tooltip(&model.message_catalog)),
                        },
                        #[watch]
                        set_visible_child_name: busy_page_name(model.evidence_refresh.is_running()),
                    },
                },

                #[wrap(Some)]
                set_content = &gtk::Stack {
                    #[local_ref]
                    add_named[Some(LOADING_PAGE_NAME)] = status_loading_page -> adw::StatusPage {},
                    add_named[Some(LOADED_PAGE_NAME)] = &adw::PreferencesPage {
                        add: status_group,
                        add: model.engine_settings_sections.widget(),
                        add: model.system_changes_group.widget(),
                        add: model.daemon_log_group.widget(),
                    },
                    #[watch]
                    set_visible_child_name: model.first_load().shown_page_name(),
                },
            },
        }
    }

    fn init(
        ScanEnginePageInit {
            message_catalog,
            sandbox_kind,
            moment_formatters,
        }: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = Self {
            message_catalog: Rc::clone(&message_catalog),
            moment_formatters: Rc::clone(&moment_formatters),
            sandbox_kind,
            toaster: Toaster::new(&root),
            status_rows: FactoryVecDeque::builder()
                .launch(
                    adw::PreferencesGroup::builder()
                        .title(translated_messages::scans::status_scan_title(
                            &message_catalog,
                        ))
                        .build(),
                )
                .forward(sender.input_sender(), ScanEnginePageInput::StepRequested),
            distribution_family: detect_distribution_family(sandbox_kind),
            evidence_refresh: EvidenceRefresh::NothingRunning,
            gathered_evidence: GatheredEvidence::NotGatheredYet,
            clamd_socket_view: ClamdSocketView::SocketInspecting,
            engine_settings_sections: EngineSettingsSections::builder()
                .launch(EngineSettingsSectionsInit {
                    message_catalog: Rc::clone(&message_catalog),
                    moment_formatters: Rc::clone(&moment_formatters),
                    settings_layout: SCAN_ENGINE_SETTINGS_LAYOUT,
                    sandbox_kind,
                })
                .forward(sender.input_sender(), ScanEnginePageInput::from),
            system_changes_group: SystemChangesGroup::builder()
                .launch(SystemChangesGroupInit {
                    message_catalog: Rc::clone(&message_catalog),
                    moment_formatters: Rc::clone(&moment_formatters),
                    audit_topic: AuditTopic::EngineChanges,
                    group_description:
                        translated_messages::scans::engine_detection_settings_description(
                            &message_catalog,
                        ),
                    empty_title: translated_messages::scans::no_engine_detection_title(
                        &message_catalog,
                    ),
                })
                .detach(),
            daemon_log_group: ServiceLogGroup::builder()
                .launch(ServiceLogGroupInit {
                    message_catalog: Rc::clone(&message_catalog),
                    moment_formatters,
                    group_title: translated_messages::scans::clamd_log_title(&message_catalog),
                    missing_log_title: translated_messages::scans::no_clamd_log_title(
                        &message_catalog,
                    ),
                    export_file_name: "clamd-logs.txt",
                    log_updates: daemon_log_updates(sandbox_kind).boxed(),
                })
                .forward(sender.input_sender(), ScanEnginePageInput::from),
        };
        let status_group = &model.status_rows.widget().clone();
        let status_loading_page = &loading_status_page(
            &translated_messages::scans::checking_scan_engine(&message_catalog),
        );
        let widgets = view_output!();
        Self::inspect_socket(sandbox_kind, &sender);
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        page_input: ScanEnginePageInput,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        let sandbox_kind = self.sandbox_kind;
        match page_input {
            ScanEnginePageInput::RefreshRequested => {
                Self::report_output(&sender, ScanEnginePageOutput::EvidenceRefreshRequested);
            }
            ScanEnginePageInput::EvidenceRefreshChanged(evidence_refresh) => {
                self.evidence_refresh = evidence_refresh;
            }
            ScanEnginePageInput::EvidenceGathered(gathered_evidence) => {
                self.gathered_evidence = gathered_evidence;
                self.show_status_steps();
                self.system_changes_group
                    .emit(SystemChangesGroupInput::ReloadRequested);
                Self::inspect_socket(sandbox_kind, &sender);
            }
            ScanEnginePageInput::SettingsNoticeReceived(settings_notice) => {
                self.toaster.add_toast(engine_settings_notice_toast(
                    &message_catalog,
                    &settings_notice,
                ));
                match settings_change_follow_up(&settings_notice) {
                    SettingsChangeFollowUp::ReloadChangesAndEvidence => {
                        self.system_changes_group
                            .emit(SystemChangesGroupInput::ReloadRequested);
                        Self::report_output(
                            &sender,
                            ScanEnginePageOutput::EvidenceRefreshRequested,
                        );
                    }
                    SettingsChangeFollowUp::NothingToReload => {}
                }
            }
            ScanEnginePageInput::StepRequested(TimelineStepRowOutput::ActionChosen(
                chosen_action,
            )) => match chosen_action {},
            ScanEnginePageInput::StepRequested(TimelineStepRowOutput::CopyRequested(
                copied_command,
            )) => {
                copy_command_to_clipboard(root, &self.toaster, &message_catalog, &copied_command);
            }
            ScanEnginePageInput::LogToastRequested(toast_text) => {
                self.toaster.add_toast(plain_text_toast(&toast_text));
            }
        }
    }

    fn update_cmd(
        &mut self,
        page_command: ScanEnginePageCommand,
        _sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match page_command {
            ScanEnginePageCommand::SocketInspected(socket_ownership) => {
                self.clamd_socket_view = ClamdSocketView::SocketInspected(socket_ownership);
                self.show_status_steps();
            }
        }
    }
}

#[cfg(test)]
mod scan_engine_component_tests {
    use super::*;

    #[test]
    fn child_toast_requests_become_page_notices() {
        assert!(matches!(
            ScanEnginePageInput::from(EngineSettingsSectionsOutput::ToastRequested(
                EngineSettingsNotice::ChangeSnippetCopied
            )),
            ScanEnginePageInput::SettingsNoticeReceived(EngineSettingsNotice::ChangeSnippetCopied)
        ));
        assert!(matches!(
            ScanEnginePageInput::from(ServiceLogGroupOutput::ToastRequested("Exported.".to_owned())),
            ScanEnginePageInput::LogToastRequested(toast_text) if toast_text == "Exported."
        ));
    }

    #[test]
    fn one_settings_component_and_so_one_unlock_shows_both_engine_groups() {
        assert!(SCAN_ENGINE_SETTINGS_LAYOUT.shows_detection_switches());
    }
}

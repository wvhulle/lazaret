use std::rc::Rc;

use futures::StreamExt;
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller,
    abstractions::Toaster, adw,
};

use crate::{
    application_window::protection_evidence_refresh::{
        EvidenceRefreshRequested, EvidenceUpdate, GatheredEvidence,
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
        scan_engine_state::ClamdSocketView,
    },
    shared_widgets::{
        engine_settings::engine_settings_sections::{
            EngineSettingsLayout, EngineSettingsNotice, EngineSettingsSections,
            EngineSettingsSectionsInit, EngineSettingsSectionsOutput, SettingsChangeFollowUp,
            engine_settings_notice_toast, settings_change_follow_up,
        },
        evidence_page_frame::{
            EvidencePageFrame, EvidencePageFrameInit, EvidencePageFrameInput,
            EvidencePageFrameOutput, EvidencePageTexts,
        },
        plain_toast::plain_text_toast,
        service_log::service_log_group::{
            ServiceLogGroup, ServiceLogGroupInit, ServiceLogGroupOutput,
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
    message_catalog: Rc<MessageCatalog>,
    moment_formatters: Rc<MomentFormatters>,
    sandbox_kind: SandboxKind,
    toaster: Toaster,
    distribution_family: DistributionFamily,
    gathered_evidence: GatheredEvidence,
    clamd_socket_view: ClamdSocketView,
    evidence_frame: Controller<EvidencePageFrame<ScanEngineAction>>,
    _engine_settings_sections: Controller<EngineSettingsSections>,
    system_changes_group: Controller<SystemChangesGroup>,
    _daemon_log_group: Controller<ServiceLogGroup>,
}

#[derive(Debug)]
pub enum ScanEnginePageInput {
    RefreshRequested,
    EvidenceUpdated(EvidenceUpdate),
    SettingsNoticeReceived(EngineSettingsNotice),
    LogToastRequested(String),
}

impl From<EvidenceUpdate> for ScanEnginePageInput {
    fn from(evidence_update: EvidenceUpdate) -> Self {
        Self::EvidenceUpdated(evidence_update)
    }
}

impl From<EvidencePageFrameOutput<ScanEngineAction>> for ScanEnginePageInput {
    fn from(frame_output: EvidencePageFrameOutput<ScanEngineAction>) -> Self {
        match frame_output {
            EvidencePageFrameOutput::RefreshRequested => Self::RefreshRequested,
            EvidencePageFrameOutput::ActionChosen(chosen_action) => match chosen_action {},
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
    fn inspect_socket(sandbox_kind: SandboxKind, sender: &ComponentSender<Self>) {
        sender.oneshot_command(async move {
            ScanEnginePageCommand::SocketInspected(
                inspect_clamd_socket_off_thread(sandbox_kind).await,
            )
        });
    }

    fn show_status_steps(&self) {
        let GatheredEvidence::Gathered {
            protection_evidence,
            ..
        } = &self.gathered_evidence
        else {
            return;
        };
        self.evidence_frame
            .emit(EvidencePageFrameInput::StepsChanged(scan_engine_steps(
                &self.message_catalog,
                &self.moment_formatters,
                protection_evidence,
                &self.clamd_socket_view,
                self.distribution_family,
            )));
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
    type Output = EvidenceRefreshRequested;
    type CommandOutput = ScanEnginePageCommand;

    view! {
        adw::ToastOverlay {
            set_child: Some(model.evidence_frame.widget()),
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
        let engine_settings_sections = EngineSettingsSections::builder()
            .launch(EngineSettingsSectionsInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                settings_layout: SCAN_ENGINE_SETTINGS_LAYOUT,
                sandbox_kind,
            })
            .forward(sender.input_sender(), ScanEnginePageInput::from);
        let system_changes_group = SystemChangesGroup::builder()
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
            .detach();
        let daemon_log_group = ServiceLogGroup::builder()
            .launch(ServiceLogGroupInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                group_title: translated_messages::scans::clamd_log_title(&message_catalog),
                missing_log_title: translated_messages::scans::no_clamd_log_title(&message_catalog),
                export_file_name: "clamd-logs.txt",
                log_updates: daemon_log_updates(sandbox_kind).boxed(),
            })
            .forward(sender.input_sender(), ScanEnginePageInput::from);
        let evidence_frame = EvidencePageFrame::builder()
            .launch(EvidencePageFrameInit {
                message_catalog: Rc::clone(&message_catalog),
                toast_overlay: root.clone(),
                page_texts: EvidencePageTexts {
                    refresh_tooltip: translated_messages::scans::check_again_scan_tooltip(
                        &message_catalog,
                    ),
                    checking_tooltip: translated_messages::scans::checking_scan_tooltip(
                        &message_catalog,
                    ),
                    loading_title: translated_messages::scans::checking_scan_engine(
                        &message_catalog,
                    ),
                    status_title: translated_messages::scans::status_scan_title(&message_catalog),
                },
                content_groups: vec![
                    engine_settings_sections.widget().clone(),
                    system_changes_group.widget().clone(),
                    daemon_log_group.widget().clone(),
                ],
            })
            .forward(sender.input_sender(), ScanEnginePageInput::from);
        let model = Self {
            message_catalog,
            moment_formatters,
            sandbox_kind,
            toaster: Toaster::new(&root),
            distribution_family: detect_distribution_family(sandbox_kind),
            gathered_evidence: GatheredEvidence::NotGatheredYet,
            clamd_socket_view: ClamdSocketView::SocketInspecting,
            evidence_frame,
            _engine_settings_sections: engine_settings_sections,
            system_changes_group,
            _daemon_log_group: daemon_log_group,
        };
        let widgets = view_output!();
        Self::inspect_socket(sandbox_kind, &sender);
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        page_input: ScanEnginePageInput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        let sandbox_kind = self.sandbox_kind;
        match page_input {
            ScanEnginePageInput::RefreshRequested => {
                let _shell_closed = sender.output(EvidenceRefreshRequested);
            }
            ScanEnginePageInput::EvidenceUpdated(evidence_update) => {
                self.evidence_frame
                    .emit(EvidencePageFrameInput::EvidenceUpdated(
                        evidence_update.clone(),
                    ));
                if let EvidenceUpdate::Gathered(gathered_evidence) = evidence_update {
                    self.gathered_evidence = gathered_evidence;
                    self.show_status_steps();
                    self.system_changes_group
                        .emit(SystemChangesGroupInput::ReloadRequested);
                    Self::inspect_socket(sandbox_kind, &sender);
                }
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
                        let _shell_closed = sender.output(EvidenceRefreshRequested);
                    }
                    SettingsChangeFollowUp::NothingToReload => {}
                }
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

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
        protection_evidence::host_protection_evidence::ON_ACCESS_SERVICE_UNITS,
        systemd_journal::service_log_contents::unit_journal_log_updates,
    },
    scans::on_access_page::on_access_presentation::{OnAccessAction, on_access_page_steps},
    shared_widgets::{
        engine_settings::engine_settings_sections::{
            EngineSettingsLayout, EngineSettingsNotice, EngineSettingsSection,
            EngineSettingsSections, EngineSettingsSectionsInit, EngineSettingsSectionsOutput,
            SettingsChangeFollowUp, engine_settings_notice_toast, settings_change_follow_up,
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

pub struct OnAccessPage {
    message_catalog: Rc<MessageCatalog>,
    moment_formatters: Rc<MomentFormatters>,
    toaster: Toaster,
    distribution_family: DistributionFamily,
    gathered_evidence: GatheredEvidence,
    evidence_frame: Controller<EvidencePageFrame<OnAccessAction>>,
    _on_access_settings_sections: Controller<EngineSettingsSections>,
    system_changes_group: Controller<SystemChangesGroup>,
    _clamonacc_log_group: Controller<ServiceLogGroup>,
}

#[derive(Debug)]
pub enum OnAccessPageInput {
    RefreshRequested,
    EvidenceUpdated(EvidenceUpdate),
    SettingsNoticeReceived(EngineSettingsNotice),
    LogToastRequested(String),
}

impl From<EvidenceUpdate> for OnAccessPageInput {
    fn from(evidence_update: EvidenceUpdate) -> Self {
        Self::EvidenceUpdated(evidence_update)
    }
}

impl From<EvidencePageFrameOutput<OnAccessAction>> for OnAccessPageInput {
    fn from(frame_output: EvidencePageFrameOutput<OnAccessAction>) -> Self {
        match frame_output {
            EvidencePageFrameOutput::RefreshRequested => Self::RefreshRequested,
            EvidencePageFrameOutput::ActionChosen(chosen_action) => match chosen_action {},
        }
    }
}

impl From<EngineSettingsSectionsOutput> for OnAccessPageInput {
    fn from(settings_output: EngineSettingsSectionsOutput) -> Self {
        match settings_output {
            EngineSettingsSectionsOutput::ToastRequested(settings_notice) => {
                Self::SettingsNoticeReceived(settings_notice)
            }
        }
    }
}

impl From<ServiceLogGroupOutput> for OnAccessPageInput {
    fn from(log_output: ServiceLogGroupOutput) -> Self {
        match log_output {
            ServiceLogGroupOutput::ToastRequested(toast_text) => {
                Self::LogToastRequested(toast_text)
            }
        }
    }
}

impl OnAccessPage {
    fn show_status_steps(&self) {
        let GatheredEvidence::Gathered {
            protection_evidence,
            ..
        } = &self.gathered_evidence
        else {
            return;
        };
        self.evidence_frame
            .emit(EvidencePageFrameInput::StepsChanged(on_access_page_steps(
                &self.message_catalog,
                &self.moment_formatters,
                protection_evidence,
                self.distribution_family,
            )));
    }
}

pub struct OnAccessPageInit {
    pub message_catalog: Rc<MessageCatalog>,
    pub sandbox_kind: SandboxKind,
    pub moment_formatters: Rc<MomentFormatters>,
}

#[relm4::component(pub)]
impl Component for OnAccessPage {
    type Init = OnAccessPageInit;
    type Input = OnAccessPageInput;
    type Output = EvidenceRefreshRequested;
    type CommandOutput = ();

    view! {
        adw::ToastOverlay {
            set_child: Some(model.evidence_frame.widget()),
        }
    }

    fn init(
        OnAccessPageInit {
            message_catalog,
            sandbox_kind,
            moment_formatters,
        }: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let on_access_settings_sections = EngineSettingsSections::builder()
            .launch(EngineSettingsSectionsInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                settings_layout: EngineSettingsLayout::SingleSection(
                    EngineSettingsSection::OnAccessScanning,
                ),
                sandbox_kind,
            })
            .forward(sender.input_sender(), OnAccessPageInput::from);
        let system_changes_group = SystemChangesGroup::builder()
            .launch(SystemChangesGroupInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                audit_topic: AuditTopic::OnAccessChanges,
                group_description: translated_messages::scans::access_settings_changed_description(
                    &message_catalog,
                ),
                empty_title: translated_messages::scans::no_access_settings_title(&message_catalog),
            })
            .detach();
        let clamonacc_log_group = ServiceLogGroup::builder()
            .launch(ServiceLogGroupInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                group_title: translated_messages::scans::clamonacc_log_title(&message_catalog),
                missing_log_title: translated_messages::scans::clamonacc_not_written_title(
                    &message_catalog,
                ),
                export_file_name: "clamonacc-logs.txt",
                log_updates: unit_journal_log_updates(&ON_ACCESS_SERVICE_UNITS).boxed(),
            })
            .forward(sender.input_sender(), OnAccessPageInput::from);
        let evidence_frame = EvidencePageFrame::builder()
            .launch(EvidencePageFrameInit {
                message_catalog: Rc::clone(&message_catalog),
                toast_overlay: root.clone(),
                page_texts: EvidencePageTexts {
                    refresh_tooltip: translated_messages::scans::check_again_access_tooltip(
                        &message_catalog,
                    ),
                    checking_tooltip: translated_messages::scans::checking_access_tooltip(
                        &message_catalog,
                    ),
                    loading_title: translated_messages::scans::checking_access_scanning(
                        &message_catalog,
                    ),
                    status_title: translated_messages::scans::status_access_title(&message_catalog),
                },
                content_groups: vec![
                    on_access_settings_sections.widget().clone(),
                    system_changes_group.widget().clone(),
                    clamonacc_log_group.widget().clone(),
                ],
            })
            .forward(sender.input_sender(), OnAccessPageInput::from);
        let model = Self {
            message_catalog,
            moment_formatters,
            toaster: Toaster::new(&root),
            distribution_family: detect_distribution_family(sandbox_kind),
            gathered_evidence: GatheredEvidence::NotGatheredYet,
            evidence_frame,
            _on_access_settings_sections: on_access_settings_sections,
            system_changes_group,
            _clamonacc_log_group: clamonacc_log_group,
        };
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        page_input: OnAccessPageInput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        match page_input {
            OnAccessPageInput::RefreshRequested => {
                let _shell_closed = sender.output(EvidenceRefreshRequested);
            }
            OnAccessPageInput::EvidenceUpdated(evidence_update) => {
                self.evidence_frame
                    .emit(EvidencePageFrameInput::EvidenceUpdated(
                        evidence_update.clone(),
                    ));
                if let EvidenceUpdate::Gathered(gathered_evidence) = evidence_update {
                    self.gathered_evidence = gathered_evidence;
                    self.show_status_steps();
                    self.system_changes_group
                        .emit(SystemChangesGroupInput::ReloadRequested);
                }
            }
            OnAccessPageInput::SettingsNoticeReceived(settings_notice) => {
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
            OnAccessPageInput::LogToastRequested(toast_text) => {
                self.toaster.add_toast(plain_text_toast(&toast_text));
            }
        }
    }
}

#[cfg(test)]
mod on_access_component_tests {
    use super::*;

    #[test]
    fn child_toast_requests_become_page_notices() {
        assert!(matches!(
            OnAccessPageInput::from(EngineSettingsSectionsOutput::ToastRequested(
                EngineSettingsNotice::StaleConfirmationDropped
            )),
            OnAccessPageInput::SettingsNoticeReceived(
                EngineSettingsNotice::StaleConfirmationDropped
            )
        ));
        assert!(matches!(
            OnAccessPageInput::from(ServiceLogGroupOutput::ToastRequested(
                "Log copied to clipboard".to_owned()
            )),
            OnAccessPageInput::LogToastRequested(_)
        ));
    }
}

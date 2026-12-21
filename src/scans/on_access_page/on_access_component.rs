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
        protection_evidence::host_protection_evidence::ON_ACCESS_SERVICE_UNITS,
        systemd_journal::service_log_contents::unit_journal_log_updates,
    },
    scans::on_access_page::{
        on_access_presentation::{OnAccessAction, on_access_page_steps},
        on_access_state::OnAccessPageOutput,
    },
    shared_widgets::{
        engine_settings::engine_settings_sections::{
            EngineSettingsLayout, EngineSettingsNotice, EngineSettingsSection,
            EngineSettingsSections, EngineSettingsSectionsInit, EngineSettingsSectionsOutput,
            SettingsChangeFollowUp, engine_settings_notice_toast, settings_change_follow_up,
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

pub struct OnAccessPage {
    pub message_catalog: Rc<MessageCatalog>,
    moment_formatters: Rc<MomentFormatters>,
    toaster: Toaster,
    status_rows: FactoryVecDeque<TimelineStepRow<OnAccessAction>>,
    distribution_family: DistributionFamily,
    evidence_refresh: EvidenceRefresh,
    gathered_evidence: GatheredEvidence,
    on_access_settings_sections: Controller<EngineSettingsSections>,
    system_changes_group: Controller<SystemChangesGroup>,
    clamonacc_log_group: Controller<ServiceLogGroup>,
}

#[derive(Debug)]
pub enum OnAccessPageInput {
    RefreshRequested,
    EvidenceRefreshChanged(EvidenceRefresh),
    EvidenceGathered(GatheredEvidence),
    SettingsNoticeReceived(EngineSettingsNotice),
    StepRequested(TimelineStepRowOutput<OnAccessAction>),
    LogToastRequested(String),
}

impl From<EvidenceUpdate> for OnAccessPageInput {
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
    const fn first_load(&self) -> FirstLoad {
        match self.gathered_evidence {
            GatheredEvidence::NotGatheredYet => FirstLoad::StillLoading,
            GatheredEvidence::Gathered { .. } => FirstLoad::LoadFinished,
        }
    }

    fn report_output(sender: &ComponentSender<Self>, page_output: OnAccessPageOutput) {
        let _shell_closed = sender.output(page_output);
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
            on_access_page_steps(
                &message_catalog,
                &moment_formatters,
                protection_evidence,
                self.distribution_family,
            ),
        );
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
    type Output = OnAccessPageOutput;
    type CommandOutput = ();

    view! {
        adw::ToastOverlay {
            #[wrap(Some)]
            set_child = &adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {
                    pack_end = &gtk::Stack {
                        add_named[Some(IDLE_PAGE_NAME)] = &gtk::Button {
                            set_icon_name: "view-refresh-symbolic",
                            set_tooltip_text: Some(&translated_messages::scans::check_again_access_tooltip(&model.message_catalog)),
                            connect_clicked => OnAccessPageInput::RefreshRequested,
                        },
                        add_named[Some(BUSY_PAGE_NAME)] = &adw::Spinner {
                            set_halign: gtk::Align::Center,
                            set_valign: gtk::Align::Center,
                            set_tooltip_text: Some(&translated_messages::scans::checking_access_tooltip(&model.message_catalog)),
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
                        add: model.on_access_settings_sections.widget(),
                        add: model.system_changes_group.widget(),
                        add: model.clamonacc_log_group.widget(),
                    },
                    #[watch]
                    set_visible_child_name: model.first_load().shown_page_name(),
                },
            },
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
        let model = Self {
            message_catalog: Rc::clone(&message_catalog),
            moment_formatters: Rc::clone(&moment_formatters),
            toaster: Toaster::new(&root),
            status_rows: FactoryVecDeque::builder()
                .launch(
                    adw::PreferencesGroup::builder()
                        .title(translated_messages::scans::status_access_title(
                            &message_catalog,
                        ))
                        .build(),
                )
                .forward(sender.input_sender(), OnAccessPageInput::StepRequested),
            distribution_family: detect_distribution_family(sandbox_kind),
            evidence_refresh: EvidenceRefresh::NothingRunning,
            gathered_evidence: GatheredEvidence::NotGatheredYet,
            on_access_settings_sections: EngineSettingsSections::builder()
                .launch(EngineSettingsSectionsInit {
                    message_catalog: Rc::clone(&message_catalog),
                    moment_formatters: Rc::clone(&moment_formatters),
                    settings_layout: EngineSettingsLayout::SingleSection(
                        EngineSettingsSection::OnAccessScanning,
                    ),
                    sandbox_kind,
                })
                .forward(sender.input_sender(), OnAccessPageInput::from),
            system_changes_group: SystemChangesGroup::builder()
                .launch(SystemChangesGroupInit {
                    message_catalog: Rc::clone(&message_catalog),
                    moment_formatters: Rc::clone(&moment_formatters),
                    audit_topic: AuditTopic::OnAccessChanges,
                    group_description:
                        translated_messages::scans::access_settings_changed_description(
                            &message_catalog,
                        ),
                    empty_title: translated_messages::scans::no_access_settings_title(
                        &message_catalog,
                    ),
                })
                .detach(),
            clamonacc_log_group: ServiceLogGroup::builder()
                .launch(ServiceLogGroupInit {
                    message_catalog: Rc::clone(&message_catalog),
                    moment_formatters,
                    group_title: translated_messages::scans::clamonacc_log_title(&message_catalog),
                    missing_log_title: translated_messages::scans::clamonacc_not_written_title(
                        &message_catalog,
                    ),
                    export_file_name: "clamonacc-logs.txt",
                    log_updates: unit_journal_log_updates(&ON_ACCESS_SERVICE_UNITS).boxed(),
                })
                .forward(sender.input_sender(), OnAccessPageInput::from),
        };
        let status_group = &model.status_rows.widget().clone();
        let status_loading_page = &loading_status_page(
            &translated_messages::scans::checking_access_scanning(&message_catalog),
        );
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        page_input: OnAccessPageInput,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        match page_input {
            OnAccessPageInput::RefreshRequested => {
                Self::report_output(&sender, OnAccessPageOutput::EvidenceRefreshRequested);
            }
            OnAccessPageInput::EvidenceRefreshChanged(evidence_refresh) => {
                self.evidence_refresh = evidence_refresh;
            }
            OnAccessPageInput::EvidenceGathered(gathered_evidence) => {
                self.gathered_evidence = gathered_evidence;
                self.show_status_steps();
                self.system_changes_group
                    .emit(SystemChangesGroupInput::ReloadRequested);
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
                        Self::report_output(&sender, OnAccessPageOutput::EvidenceRefreshRequested);
                    }
                    SettingsChangeFollowUp::NothingToReload => {}
                }
            }
            OnAccessPageInput::StepRequested(TimelineStepRowOutput::ActionChosen(
                chosen_action,
            )) => match chosen_action {},
            OnAccessPageInput::StepRequested(TimelineStepRowOutput::CopyRequested(
                copied_command,
            )) => {
                copy_command_to_clipboard(root, &self.toaster, &message_catalog, &copied_command);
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

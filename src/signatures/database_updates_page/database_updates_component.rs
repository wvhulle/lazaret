use std::rc::Rc;

use futures::StreamExt;
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller,
    abstractions::Toaster, adw,
};

use crate::{
    application_window::protection_evidence_refresh::{EvidenceUpdate, GatheredEvidence},
    host_services::{
        activity_history::activity_history_database::{ActivityHistory, ActivityHistoryFailure},
        clamav_programs::distribution_install_guides::{
            DistributionFamily, detect_distribution_family,
        },
        desktop::{
            desktop_notifications::notify_outside_the_window,
            failure_journal_log::log_failure_to_journal, flatpak_sandbox::SandboxKind,
            locale_formatting::MomentFormatters,
        },
        systemd_bus::host_systemd_units::SystemBusAccess,
    },
    shared_widgets::{
        activity_entries::{
            activity_history_filter::ActivityHistoryFilter,
            activity_history_group::{
                ActivityHistoryGroup, ActivityHistoryGroupInit, ActivityHistoryGroupInput,
            },
        },
        component_streams::run_stream_then,
        database_migration_failure_text::describe_history_failure,
        engine_settings::engine_settings_sections::{
            EngineSettingsLayout, EngineSettingsNotice, EngineSettingsSection,
            EngineSettingsSections, EngineSettingsSectionsInit, EngineSettingsSectionsOutput,
            engine_settings_notice_toast,
        },
        evidence_page_frame::{
            EvidencePageFrame, EvidencePageFrameInit, EvidencePageFrameInput,
            EvidencePageFrameOutput, EvidencePageTexts,
        },
        plain_toast::plain_text_toast,
    },
    signatures::database_updates_page::{
        database_updates_presentation::{DatabaseUpdateAction, database_update_steps},
        database_updates_state::{
            DatabaseUpdatesPageOutput, SignatureUpdateControl, UpdateFinishEffects,
            UpdateStartDecision,
        },
        signature_update_run::{
            database_update_events::{DatabaseUpdateEvent, database_update_events},
            signature_update_session::{DatabaseHostStatus, load_host_status},
        },
    },
    translated_messages,
    translated_messages::MessageCatalog,
};

const UPDATE_BATCH_SIZE: usize = 64;

pub struct DatabaseUpdatesPageInit {
    pub message_catalog: Rc<MessageCatalog>,
    pub moment_formatters: Rc<MomentFormatters>,
    pub system_bus: SystemBusAccess,
    pub activity_history: ActivityHistory,
    pub sandbox_kind: SandboxKind,
}

pub struct DatabaseUpdatesPage {
    message_catalog: Rc<MessageCatalog>,
    moment_formatters: Rc<MomentFormatters>,
    system_bus: SystemBusAccess,
    sandbox_kind: SandboxKind,
    toaster: Toaster,
    activity_history: ActivityHistory,
    update_control: SignatureUpdateControl,
    distribution_family: DistributionFamily,
    gathered_evidence: GatheredEvidence,
    evidence_frame: Controller<EvidencePageFrame<DatabaseUpdateAction>>,
    _update_settings_sections: Controller<EngineSettingsSections>,
    history_group: Controller<ActivityHistoryGroup>,
}

#[derive(Debug)]
pub enum DatabaseUpdatesPageInput {
    RefreshRequested,
    EvidenceUpdated(EvidenceUpdate),
    SignatureUpdateRequested,
    SettingsNoticeReceived(EngineSettingsNotice),
    StepActionChosen(DatabaseUpdateAction),
    HistoryReloadRequested,
}

impl From<EvidenceUpdate> for DatabaseUpdatesPageInput {
    fn from(evidence_update: EvidenceUpdate) -> Self {
        Self::EvidenceUpdated(evidence_update)
    }
}

impl From<EvidencePageFrameOutput<DatabaseUpdateAction>> for DatabaseUpdatesPageInput {
    fn from(frame_output: EvidencePageFrameOutput<DatabaseUpdateAction>) -> Self {
        match frame_output {
            EvidencePageFrameOutput::RefreshRequested => Self::RefreshRequested,
            EvidencePageFrameOutput::ActionChosen(chosen_action) => {
                Self::StepActionChosen(chosen_action)
            }
        }
    }
}

#[derive(Debug)]
pub enum DatabaseUpdatesPageCommand {
    HostStatusLoaded(DatabaseHostStatus),
    UpdateBatchArrived(Vec<DatabaseUpdateEvent>),
    UpdateStreamFinished,
    ActivityRecordingFinished(Result<(), ActivityHistoryFailure>),
}

impl From<EngineSettingsSectionsOutput> for DatabaseUpdatesPageInput {
    fn from(settings_output: EngineSettingsSectionsOutput) -> Self {
        match settings_output {
            EngineSettingsSectionsOutput::ToastRequested(settings_notice) => {
                Self::SettingsNoticeReceived(settings_notice)
            }
        }
    }
}

impl DatabaseUpdatesPage {
    fn report_output(sender: &ComponentSender<Self>, page_output: DatabaseUpdatesPageOutput) {
        let _shell_closed = sender.output(page_output);
    }

    fn show_status_steps(&self) {
        let GatheredEvidence::Gathered {
            protection_evidence,
            gathered_at,
        } = &self.gathered_evidence
        else {
            return;
        };
        self.evidence_frame
            .emit(EvidencePageFrameInput::StepsChanged(database_update_steps(
                &self.message_catalog,
                protection_evidence,
                &self.update_control.update_view(&self.message_catalog),
                &self.moment_formatters,
                *gathered_at,
                self.distribution_family,
            )));
    }

    fn refresh_host_status(
        system_bus: SystemBusAccess,
        sandbox_kind: SandboxKind,
        sender: &ComponentSender<Self>,
    ) {
        sender.oneshot_command(async move {
            DatabaseUpdatesPageCommand::HostStatusLoaded(
                load_host_status(&system_bus, sandbox_kind).await,
            )
        });
    }

    fn follow_start_decision(
        &mut self,
        start_decision: UpdateStartDecision,
        sender: &ComponentSender<Self>,
    ) {
        let sandbox_kind = self.sandbox_kind;
        match start_decision {
            UpdateStartDecision::StartUpdateNow(update_plan) => {
                let update_stream = run_stream_then(
                    sender,
                    database_update_events(self.system_bus.clone(), sandbox_kind, update_plan)
                        .ready_chunks(UPDATE_BATCH_SIZE)
                        .map(DatabaseUpdatesPageCommand::UpdateBatchArrived),
                    DatabaseUpdatesPageCommand::UpdateStreamFinished,
                );
                self.update_control
                    .update_started(update_plan, update_stream);
            }
            UpdateStartDecision::UpdateQueued | UpdateStartDecision::NothingToStart => {}
        }
        self.show_status_steps();
    }

    fn finish_update(&mut self, sender: &ComponentSender<Self>) {
        let message_catalog = Rc::clone(&self.message_catalog);
        let sandbox_kind = self.sandbox_kind;
        let finished_effects = match self.update_control.update_stream_ended(&message_catalog) {
            UpdateFinishEffects::UpdateFinished(finished_effects) => finished_effects,
            UpdateFinishEffects::StaleStreamEnding => return,
        };
        notify_outside_the_window(
            "update-finished",
            &translated_messages::signatures::database_update_finished(&message_catalog),
            &finished_effects.summary_line,
        );
        self.toaster
            .add_toast(plain_text_toast(&finished_effects.summary_line));
        let activity_history = self.activity_history.clone();
        let activity_entry = finished_effects.activity_entry;
        sender.oneshot_command(async move {
            DatabaseUpdatesPageCommand::ActivityRecordingFinished(
                activity_history.record_activity(activity_entry).await,
            )
        });
        Self::refresh_host_status(self.system_bus.clone(), sandbox_kind, sender);
        self.show_status_steps();
        finished_effects
            .page_outputs
            .into_iter()
            .for_each(|page_output| Self::report_output(sender, page_output));
    }
}

#[relm4::component(pub)]
impl Component for DatabaseUpdatesPage {
    type Init = DatabaseUpdatesPageInit;
    type Input = DatabaseUpdatesPageInput;
    type Output = DatabaseUpdatesPageOutput;
    type CommandOutput = DatabaseUpdatesPageCommand;

    view! {
        adw::ToastOverlay {
            set_child: Some(model.evidence_frame.widget()),
        }
    }

    fn init(
        DatabaseUpdatesPageInit {
            message_catalog,
            moment_formatters,
            activity_history,
            sandbox_kind,
            system_bus,
        }: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let update_settings_sections = EngineSettingsSections::builder()
            .launch(EngineSettingsSectionsInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                settings_layout: EngineSettingsLayout::SingleSection(
                    EngineSettingsSection::SignatureUpdates,
                ),
                sandbox_kind,
            })
            .forward(sender.input_sender(), DatabaseUpdatesPageInput::from);
        let history_group = ActivityHistoryGroup::builder()
            .launch(ActivityHistoryGroupInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                activity_history: activity_history.clone(),
                history_filter: ActivityHistoryFilter::SignatureUpdates,
                group_title: translated_messages::signatures::update_history_title(
                    &message_catalog,
                ),
                group_description:
                    translated_messages::signatures::updates_started_lazaret_description(
                        &message_catalog,
                    ),
            })
            .detach();
        let evidence_frame = EvidencePageFrame::builder()
            .launch(EvidencePageFrameInit {
                message_catalog: Rc::clone(&message_catalog),
                toast_overlay: root.clone(),
                page_texts: EvidencePageTexts {
                    refresh_tooltip: translated_messages::signatures::check_again_database_tooltip(
                        &message_catalog,
                    ),
                    checking_tooltip: translated_messages::signatures::checking_database_tooltip(
                        &message_catalog,
                    ),
                    loading_title: translated_messages::signatures::checking_signatures(
                        &message_catalog,
                    ),
                    status_title: translated_messages::signatures::status_title(&message_catalog),
                },
                content_groups: vec![
                    update_settings_sections.widget().clone(),
                    history_group.widget().clone(),
                ],
            })
            .forward(sender.input_sender(), DatabaseUpdatesPageInput::from);
        let model = Self {
            message_catalog,
            moment_formatters,
            system_bus,
            sandbox_kind,
            toaster: Toaster::new(&root),
            activity_history,
            update_control: SignatureUpdateControl::new(),
            distribution_family: detect_distribution_family(sandbox_kind),
            gathered_evidence: GatheredEvidence::NotGatheredYet,
            evidence_frame,
            _update_settings_sections: update_settings_sections,
            history_group,
        };
        let widgets = view_output!();
        Self::refresh_host_status(model.system_bus.clone(), sandbox_kind, &sender);
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        page_input: DatabaseUpdatesPageInput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        match page_input {
            DatabaseUpdatesPageInput::HistoryReloadRequested => {
                self.history_group
                    .emit(ActivityHistoryGroupInput::ReloadRequested);
            }
            DatabaseUpdatesPageInput::RefreshRequested => {
                Self::report_output(&sender, DatabaseUpdatesPageOutput::EvidenceRefreshRequested);
            }
            DatabaseUpdatesPageInput::EvidenceUpdated(evidence_update) => {
                self.evidence_frame
                    .emit(EvidencePageFrameInput::EvidenceUpdated(
                        evidence_update.clone(),
                    ));
                if let EvidenceUpdate::Gathered(gathered_evidence) = evidence_update {
                    self.gathered_evidence = gathered_evidence;
                    self.show_status_steps();
                }
            }
            DatabaseUpdatesPageInput::SignatureUpdateRequested => {
                let start_decision = self.update_control.update_requested();
                self.follow_start_decision(start_decision, &sender);
            }
            DatabaseUpdatesPageInput::SettingsNoticeReceived(settings_notice) => {
                self.toaster.add_toast(engine_settings_notice_toast(
                    &message_catalog,
                    &settings_notice,
                ));
            }
            DatabaseUpdatesPageInput::StepActionChosen(DatabaseUpdateAction::UpdateSignatures) => {
                let start_decision = self.update_control.update_requested();
                self.follow_start_decision(start_decision, &sender);
            }
            DatabaseUpdatesPageInput::StepActionChosen(
                DatabaseUpdateAction::CancelSignatureUpdate,
            ) => {
                self.update_control.cancel_requested();
                self.show_status_steps();
            }
        }
    }

    fn update_cmd(
        &mut self,
        page_command: DatabaseUpdatesPageCommand,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        match page_command {
            DatabaseUpdatesPageCommand::HostStatusLoaded(host_status) => {
                let start_decision = self.update_control.host_status_loaded(host_status);
                self.follow_start_decision(start_decision, &sender);
            }
            DatabaseUpdatesPageCommand::UpdateBatchArrived(update_batch) => {
                self.update_control
                    .absorb_update_batch(&self.message_catalog, update_batch);
                self.show_status_steps();
            }
            DatabaseUpdatesPageCommand::UpdateStreamFinished => self.finish_update(&sender),
            DatabaseUpdatesPageCommand::ActivityRecordingFinished(Ok(())) => {
                self.history_group
                    .emit(ActivityHistoryGroupInput::ReloadRequested);
                Self::report_output(&sender, DatabaseUpdatesPageOutput::ActivityRecorded);
            }
            DatabaseUpdatesPageCommand::ActivityRecordingFinished(Err(recording_failure)) => {
                log_failure_to_journal(
                    "recording the update in the history failed",
                    &recording_failure,
                );
                self.toaster.add_toast(plain_text_toast(
                    &translated_messages::signatures::update_not_added_history(
                        &message_catalog,
                        describe_history_failure(&message_catalog, &recording_failure),
                    ),
                ));
            }
        }
    }
}

#[cfg(test)]
mod database_updates_component_tests {
    use super::*;
    use crate::host_services::clamav_admin_service::live_settings_client::LiveChangeOutcome;

    #[test]
    fn a_settings_toast_request_becomes_a_page_notice() {
        assert!(matches!(
            DatabaseUpdatesPageInput::from(EngineSettingsSectionsOutput::ToastRequested(
                EngineSettingsNotice::LiveChangeReported(LiveChangeOutcome::PreviousRestored)
            )),
            DatabaseUpdatesPageInput::SettingsNoticeReceived(
                EngineSettingsNotice::LiveChangeReported(LiveChangeOutcome::PreviousRestored)
            )
        ));
        assert!(matches!(
            DatabaseUpdatesPageInput::from(EngineSettingsSectionsOutput::ToastRequested(
                EngineSettingsNotice::ChangeSnippetCopied
            )),
            DatabaseUpdatesPageInput::SettingsNoticeReceived(
                EngineSettingsNotice::ChangeSnippetCopied
            )
        ));
    }
}

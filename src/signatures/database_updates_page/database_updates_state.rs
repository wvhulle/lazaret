use crate::{
    host_services::activity_history::activity_history_database::NewActivityEntry,
    shared_widgets::component_streams::RunningStream,
    signatures::database_updates_page::signature_update_run::{
        database_update_events::{DatabaseUpdateEvent, DatabaseUpdatePlan},
        signature_update_session::{
            DatabaseHostStatus, SignatureUpdateSession, SignatureUpdateView, UpdateStreamEnding,
        },
    },
    translated_messages::MessageCatalog,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DatabaseUpdatesPageOutput {
    EvidenceRefreshRequested,
    SignaturesUpdated,
    ActivityRecorded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum QueuedUpdateRequest {
    NothingQueued,
    QueuedUntilHostStatus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateStartDecision {
    StartUpdateNow(DatabaseUpdatePlan),
    UpdateQueued,
    NothingToStart,
}

#[derive(Debug)]
pub struct FinishedUpdateEffects {
    pub summary_line: String,
    pub activity_entry: NewActivityEntry,
    pub page_outputs: Vec<DatabaseUpdatesPageOutput>,
}

#[derive(Debug)]
pub enum UpdateFinishEffects {
    StaleStreamEnding,
    UpdateFinished(FinishedUpdateEffects),
}

pub fn finished_update_outputs(definitions_changed: bool) -> Vec<DatabaseUpdatesPageOutput> {
    definitions_changed
        .then_some(DatabaseUpdatesPageOutput::SignaturesUpdated)
        .into_iter()
        .chain([DatabaseUpdatesPageOutput::EvidenceRefreshRequested])
        .collect()
}

pub struct SignatureUpdateControl {
    signature_update_session: SignatureUpdateSession,
    queued_request: QueuedUpdateRequest,
}

impl SignatureUpdateControl {
    pub const fn new() -> Self {
        Self {
            signature_update_session: SignatureUpdateSession::new(),
            queued_request: QueuedUpdateRequest::NothingQueued,
        }
    }

    pub fn update_view(&self, message_catalog: &MessageCatalog) -> SignatureUpdateView {
        self.signature_update_session.update_view(message_catalog)
    }

    fn requested_start(&self) -> UpdateStartDecision {
        self.signature_update_session
            .requested_update_plan()
            .map_or(
                UpdateStartDecision::NothingToStart,
                UpdateStartDecision::StartUpdateNow,
            )
    }

    pub fn update_requested(&mut self) -> UpdateStartDecision {
        if self.signature_update_session.host_status_known() {
            self.requested_start()
        } else {
            self.queued_request = QueuedUpdateRequest::QueuedUntilHostStatus;
            UpdateStartDecision::UpdateQueued
        }
    }

    pub fn host_status_loaded(&mut self, host_status: DatabaseHostStatus) -> UpdateStartDecision {
        self.signature_update_session
            .host_status_loaded(host_status);
        match std::mem::replace(&mut self.queued_request, QueuedUpdateRequest::NothingQueued) {
            QueuedUpdateRequest::QueuedUntilHostStatus => self.requested_start(),
            QueuedUpdateRequest::NothingQueued => UpdateStartDecision::NothingToStart,
        }
    }

    pub fn update_started(
        &mut self,
        update_plan: DatabaseUpdatePlan,
        update_stream: RunningStream,
    ) {
        self.signature_update_session
            .update_started(update_plan, update_stream);
    }

    pub fn cancel_requested(&mut self) {
        self.signature_update_session.cancel_requested();
    }

    pub fn absorb_update_batch(
        &mut self,
        message_catalog: &MessageCatalog,
        update_batch: Vec<DatabaseUpdateEvent>,
    ) {
        self.signature_update_session
            .absorb_update_batch(message_catalog, update_batch);
    }

    pub fn update_stream_ended(&mut self, message_catalog: &MessageCatalog) -> UpdateFinishEffects {
        match self
            .signature_update_session
            .update_stream_ended(message_catalog)
        {
            UpdateStreamEnding::NoUpdateWasRunning => UpdateFinishEffects::StaleStreamEnding,
            UpdateStreamEnding::UpdateEnded(finished_report) => {
                UpdateFinishEffects::UpdateFinished(FinishedUpdateEffects {
                    summary_line: finished_report
                        .summary_text
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    page_outputs: finished_update_outputs(finished_report.definitions_changed),
                    activity_entry: finished_report.activity_entry,
                })
            }
        }
    }
}

#[cfg(test)]
mod database_updates_state_tests {
    use super::*;
    use crate::host_services::{
        activity_history::activity_history_database::ActivityRecord,
        clamav_programs::database_directory_status::FreshclamServiceState,
    };

    #[test]
    fn an_update_requested_before_the_host_is_known_starts_once_it_is() {
        let mut update_control = SignatureUpdateControl::new();
        assert_eq!(
            update_control.update_requested(),
            UpdateStartDecision::UpdateQueued
        );
        assert_eq!(
            update_control.host_status_loaded(DatabaseHostStatus::installed_with_service(
                FreshclamServiceState::ServiceNotFound
            )),
            UpdateStartDecision::StartUpdateNow(DatabaseUpdatePlan::RunFreshclamDirectly)
        );
        assert_eq!(
            update_control.host_status_loaded(DatabaseHostStatus::installed_with_service(
                FreshclamServiceState::ServiceNotFound
            )),
            UpdateStartDecision::NothingToStart
        );
    }

    #[test]
    fn an_update_requested_while_one_runs_starts_nothing() {
        let mut update_control = SignatureUpdateControl::new();
        update_control.host_status_loaded(DatabaseHostStatus::installed_with_service(
            FreshclamServiceState::ServiceNotFound,
        ));
        update_control.update_started(
            DatabaseUpdatePlan::RunFreshclamDirectly,
            RunningStream::already_stopped(),
        );
        assert_eq!(
            update_control.update_requested(),
            UpdateStartDecision::NothingToStart
        );
    }

    #[test]
    fn a_stale_stream_end_has_no_effects() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let mut update_control = SignatureUpdateControl::new();
        assert!(matches!(
            update_control.update_stream_ended(message_catalog),
            UpdateFinishEffects::StaleStreamEnding
        ));
    }

    #[test]
    fn a_finished_update_requests_an_evidence_refresh_and_is_recorded() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let mut update_control = SignatureUpdateControl::new();
        update_control.update_started(
            DatabaseUpdatePlan::RunFreshclamDirectly,
            RunningStream::already_stopped(),
        );
        let UpdateFinishEffects::UpdateFinished(finished_effects) =
            update_control.update_stream_ended(message_catalog)
        else {
            panic!("expected the running update to finish");
        };
        assert_eq!(
            finished_effects.page_outputs,
            vec![DatabaseUpdatesPageOutput::EvidenceRefreshRequested]
        );
        assert!(matches!(
            finished_effects.activity_entry.activity_record,
            ActivityRecord::UpdateActivity { .. }
        ));
        assert!(!finished_effects.summary_line.is_empty());
        assert!(matches!(
            update_control.update_stream_ended(message_catalog),
            UpdateFinishEffects::StaleStreamEnding
        ));
    }

    #[test]
    fn changed_definitions_also_trigger_the_quarantine_recheck() {
        assert_eq!(
            finished_update_outputs(true),
            vec![
                DatabaseUpdatesPageOutput::SignaturesUpdated,
                DatabaseUpdatesPageOutput::EvidenceRefreshRequested,
            ]
        );
    }
}

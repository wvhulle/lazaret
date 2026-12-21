use std::rc::Rc;

use relm4::{Component, ComponentController, ComponentParts, ComponentSender, Controller, adw};

use crate::{
    application_window::protection_evidence_refresh::{
        EvidenceRefreshRequested, EvidenceUpdate, GatheredEvidence,
    },
    host_services::{
        activity_history::activity_history_database::ActivityHistory,
        clamav_programs::distribution_install_guides::{
            DistributionFamily, detect_distribution_family,
        },
        desktop::{flatpak_sandbox::SandboxKind, locale_formatting::MomentFormatters},
        systemd_bus::host_systemd_units::{SystemBusAccess, UserBusAccess},
    },
    scans::scheduled_scans_page::{
        scan_schedule_component::{ScanScheduleSection, ScanScheduleSectionInit},
        scheduled_scans_presentation::{ScheduledScanAction, scheduled_scans_page_steps},
    },
    shared_widgets::{
        activity_entries::{
            activity_history_filter::ActivityHistoryFilter,
            activity_history_group::{
                ActivityHistoryGroup, ActivityHistoryGroupInit, ActivityHistoryGroupInput,
            },
        },
        evidence_page_frame::{
            EvidencePageFrame, EvidencePageFrameInit, EvidencePageFrameInput,
            EvidencePageFrameOutput, EvidencePageTexts,
        },
    },
    translated_messages,
    translated_messages::MessageCatalog,
};

pub struct ScheduledScansPageInit {
    pub message_catalog: Rc<MessageCatalog>,
    pub moment_formatters: Rc<MomentFormatters>,
    pub system_bus: SystemBusAccess,
    pub user_bus: UserBusAccess,
    pub activity_history: ActivityHistory,
    pub sandbox_kind: SandboxKind,
}

pub struct ScheduledScansPage {
    message_catalog: Rc<MessageCatalog>,
    moment_formatters: Rc<MomentFormatters>,
    distribution_family: DistributionFamily,
    gathered_evidence: GatheredEvidence,
    evidence_frame: Controller<EvidencePageFrame<ScheduledScanAction>>,
    _schedule_section: Controller<ScanScheduleSection>,
    history_group: Controller<ActivityHistoryGroup>,
}

#[derive(Debug)]
pub enum ScheduledScansPageInput {
    RefreshRequested,
    EvidenceUpdated(EvidenceUpdate),
    HistoryReloadRequested,
}

impl From<EvidenceUpdate> for ScheduledScansPageInput {
    fn from(evidence_update: EvidenceUpdate) -> Self {
        Self::EvidenceUpdated(evidence_update)
    }
}

fn page_input_for_frame_output(
    frame_output: EvidencePageFrameOutput<ScheduledScanAction>,
) -> ScheduledScansPageInput {
    match frame_output {
        EvidencePageFrameOutput::RefreshRequested => ScheduledScansPageInput::RefreshRequested,
        EvidencePageFrameOutput::ActionChosen(chosen_action) => match chosen_action {},
    }
}

impl ScheduledScansPage {
    fn show_status_steps(&self) {
        let GatheredEvidence::Gathered {
            protection_evidence,
            gathered_at,
        } = &self.gathered_evidence
        else {
            return;
        };
        self.evidence_frame
            .emit(EvidencePageFrameInput::StepsChanged(
                scheduled_scans_page_steps(
                    &self.message_catalog,
                    protection_evidence,
                    &self.moment_formatters,
                    *gathered_at,
                    self.distribution_family,
                ),
            ));
    }
}

#[relm4::component(pub)]
impl Component for ScheduledScansPage {
    type Init = ScheduledScansPageInit;
    type Input = ScheduledScansPageInput;
    type Output = EvidenceRefreshRequested;
    type CommandOutput = ();

    view! {
        adw::ToastOverlay {
            set_child: Some(model.evidence_frame.widget()),
        }
    }

    fn init(
        ScheduledScansPageInit {
            message_catalog,
            moment_formatters,
            activity_history,
            sandbox_kind,
            system_bus,
            user_bus,
        }: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let schedule_section = ScanScheduleSection::builder()
            .launch(ScanScheduleSectionInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                sandbox_kind,
                system_bus,
                user_bus,
            })
            .detach();
        let history_group = ActivityHistoryGroup::builder()
            .launch(ActivityHistoryGroupInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters: Rc::clone(&moment_formatters),
                activity_history,
                history_filter: ActivityHistoryFilter::ScheduledScans,
                group_title: translated_messages::scans::scheduled_runs_title(&message_catalog),
                group_description: translated_messages::scans::lazaret_schedule_ran_description(
                    &message_catalog,
                ),
            })
            .detach();
        let evidence_frame = EvidencePageFrame::builder()
            .launch(EvidencePageFrameInit {
                message_catalog: Rc::clone(&message_catalog),
                toast_overlay: root.clone(),
                page_texts: EvidencePageTexts {
                    refresh_tooltip: translated_messages::scans::check_again_scheduled_tooltip(
                        &message_catalog,
                    ),
                    checking_tooltip: translated_messages::scans::checking_scheduled_tooltip(
                        &message_catalog,
                    ),
                    loading_title: translated_messages::scans::checking_schedule(&message_catalog),
                    status_title: translated_messages::scans::status_scheduled_title(
                        &message_catalog,
                    ),
                },
                content_groups: vec![
                    schedule_section.widget().clone(),
                    history_group.widget().clone(),
                ],
            })
            .forward(sender.input_sender(), page_input_for_frame_output);
        let model = Self {
            message_catalog,
            moment_formatters,
            distribution_family: detect_distribution_family(sandbox_kind),
            gathered_evidence: GatheredEvidence::NotGatheredYet,
            evidence_frame,
            _schedule_section: schedule_section,
            history_group,
        };
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        page_input: ScheduledScansPageInput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match page_input {
            ScheduledScansPageInput::RefreshRequested => {
                let _shell_closed = sender.output(EvidenceRefreshRequested);
            }
            ScheduledScansPageInput::EvidenceUpdated(evidence_update) => {
                self.evidence_frame
                    .emit(EvidencePageFrameInput::EvidenceUpdated(
                        evidence_update.clone(),
                    ));
                if let EvidenceUpdate::Gathered(gathered_evidence) = evidence_update {
                    self.gathered_evidence = gathered_evidence;
                    self.show_status_steps();
                    self.history_group
                        .emit(ActivityHistoryGroupInput::ReloadRequested);
                }
            }
            ScheduledScansPageInput::HistoryReloadRequested => {
                self.history_group
                    .emit(ActivityHistoryGroupInput::ReloadRequested);
            }
        }
    }
}

use std::rc::Rc;

use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller,
    abstractions::Toaster, adw, adw::prelude::*, gtk, prelude::FactoryVecDeque,
};

use crate::{
    application_window::protection_evidence_refresh::{EvidenceRefresh, GatheredEvidence},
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
        scheduled_scans_state::ScheduledScansPageOutput,
    },
    shared_widgets::{
        activity_entries::{
            activity_history_filter::ActivityHistoryFilter,
            activity_history_group::{
                ActivityHistoryGroup, ActivityHistoryGroupInit, ActivityHistoryGroupInput,
            },
        },
        loading_indicators::{
            BUSY_PAGE_NAME, FirstLoad, IDLE_PAGE_NAME, LOADED_PAGE_NAME, LOADING_PAGE_NAME,
            busy_page_name, loading_status_page,
        },
        step_timeline::{
            timeline_step_contents::TimelineStepRowOutput,
            timeline_step_row::{TimelineStepRow, show_timeline_steps},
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
    pub message_catalog: Rc<MessageCatalog>,
    moment_formatters: Rc<MomentFormatters>,
    toaster: Toaster,
    status_rows: FactoryVecDeque<TimelineStepRow<ScheduledScanAction>>,
    distribution_family: DistributionFamily,
    evidence_refresh: EvidenceRefresh,
    gathered_evidence: GatheredEvidence,
    schedule_section: Controller<ScanScheduleSection>,
    history_group: Controller<ActivityHistoryGroup>,
}

#[derive(Debug)]
pub enum ScheduledScansPageInput {
    RefreshRequested,
    EvidenceRefreshChanged(EvidenceRefresh),
    EvidenceGathered(GatheredEvidence),
    HistoryReloadRequested,
    StepRequested(TimelineStepRowOutput<ScheduledScanAction>),
}

impl ScheduledScansPage {
    const fn first_load(&self) -> FirstLoad {
        match self.gathered_evidence {
            GatheredEvidence::NotGatheredYet => FirstLoad::StillLoading,
            GatheredEvidence::Gathered { .. } => FirstLoad::LoadFinished,
        }
    }

    fn show_status_steps(&mut self) {
        let message_catalog = Rc::clone(&self.message_catalog);
        let moment_formatters = Rc::clone(&self.moment_formatters);
        let GatheredEvidence::Gathered {
            protection_evidence,
            gathered_at,
        } = &self.gathered_evidence
        else {
            return;
        };
        show_timeline_steps(
            &message_catalog,
            &mut self.status_rows,
            scheduled_scans_page_steps(
                &message_catalog,
                protection_evidence,
                &moment_formatters,
                *gathered_at,
                self.distribution_family,
            ),
        );
    }
}

#[relm4::component(pub)]
impl Component for ScheduledScansPage {
    type Init = ScheduledScansPageInit;
    type Input = ScheduledScansPageInput;
    type Output = ScheduledScansPageOutput;
    type CommandOutput = ();

    view! {
        adw::ToastOverlay {
            #[wrap(Some)]
            set_child = &adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {
                    pack_end = &gtk::Stack {
                        add_named[Some(IDLE_PAGE_NAME)] = &gtk::Button {
                            set_icon_name: "view-refresh-symbolic",
                            set_tooltip_text: Some(&translated_messages::scans::check_again_scheduled_tooltip(&model.message_catalog)),
                            connect_clicked => ScheduledScansPageInput::RefreshRequested,
                        },
                        add_named[Some(BUSY_PAGE_NAME)] = &adw::Spinner {
                            set_halign: gtk::Align::Center,
                            set_valign: gtk::Align::Center,
                            set_tooltip_text: Some(&translated_messages::scans::checking_scheduled_tooltip(&model.message_catalog)),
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

                        add: model.schedule_section.widget(),
                        add: model.history_group.widget(),
                    },
                    #[watch]
                    set_visible_child_name: model.first_load().shown_page_name(),
                },
            },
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
        let model = Self {
            message_catalog: Rc::clone(&message_catalog),
            moment_formatters: Rc::clone(&moment_formatters),
            toaster: Toaster::new(&root),
            status_rows: FactoryVecDeque::builder()
                .launch(
                    adw::PreferencesGroup::builder()
                        .title(translated_messages::scans::status_scheduled_title(
                            &message_catalog,
                        ))
                        .build(),
                )
                .forward(
                    sender.input_sender(),
                    ScheduledScansPageInput::StepRequested,
                ),
            distribution_family: detect_distribution_family(sandbox_kind),
            evidence_refresh: EvidenceRefresh::NothingRunning,
            gathered_evidence: GatheredEvidence::NotGatheredYet,
            schedule_section: ScanScheduleSection::builder()
                .launch(ScanScheduleSectionInit {
                    message_catalog: Rc::clone(&message_catalog),
                    moment_formatters: Rc::clone(&moment_formatters),
                    sandbox_kind,
                    system_bus,
                    user_bus,
                })
                .detach(),
            history_group: ActivityHistoryGroup::builder()
                .launch(ActivityHistoryGroupInit {
                    message_catalog: Rc::clone(&message_catalog),
                    moment_formatters,
                    activity_history,
                    history_filter: ActivityHistoryFilter::ScheduledScans,
                    group_title: translated_messages::scans::scheduled_runs_title(&message_catalog),
                    group_description: translated_messages::scans::lazaret_schedule_ran_description(
                        &message_catalog,
                    ),
                })
                .detach(),
        };
        let status_group = &model.status_rows.widget().clone();
        let status_loading_page = &loading_status_page(
            &translated_messages::scans::checking_schedule(&message_catalog),
        );
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        page_input: ScheduledScansPageInput,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        match page_input {
            ScheduledScansPageInput::RefreshRequested => {
                let _shell_closed =
                    sender.output(ScheduledScansPageOutput::EvidenceRefreshRequested);
            }
            ScheduledScansPageInput::EvidenceRefreshChanged(evidence_refresh) => {
                self.evidence_refresh = evidence_refresh;
            }
            ScheduledScansPageInput::EvidenceGathered(gathered_evidence) => {
                self.gathered_evidence = gathered_evidence;
                self.show_status_steps();
                self.history_group
                    .emit(ActivityHistoryGroupInput::ReloadRequested);
            }
            ScheduledScansPageInput::HistoryReloadRequested => {
                self.history_group
                    .emit(ActivityHistoryGroupInput::ReloadRequested);
            }
            ScheduledScansPageInput::StepRequested(TimelineStepRowOutput::ActionChosen(
                chosen_action,
            )) => match chosen_action {},
            ScheduledScansPageInput::StepRequested(TimelineStepRowOutput::CopyRequested(
                copied_command,
            )) => {
                root.clipboard().set_text(&copied_command);
                self.toaster.add_toast(adw::Toast::new(
                    &translated_messages::scans::command_copied_clipboard_scheduled(
                        &message_catalog,
                    ),
                ));
            }
        }
    }
}

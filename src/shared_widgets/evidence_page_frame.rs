use std::rc::Rc;

use relm4::{
    Component, ComponentParts, ComponentSender, abstractions::Toaster, adw, adw::prelude::*, gtk,
    prelude::FactoryVecDeque,
};

use crate::{
    application_window::protection_evidence_refresh::{EvidenceRefresh, EvidenceUpdate},
    shared_widgets::{
        loading_indicators::{
            BUSY_PAGE_NAME, FirstLoad, IDLE_PAGE_NAME, LOADED_PAGE_NAME, LOADING_PAGE_NAME,
            busy_page_name, loading_status_page,
        },
        step_timeline::{
            copied_command::copy_command_to_clipboard,
            timeline_step_contents::{StepActionButton, TimelineStep, TimelineStepRowOutput},
            timeline_step_row::{TimelineStepRow, show_timeline_steps},
        },
    },
    translated_messages::MessageCatalog,
};

pub struct EvidencePageTexts {
    pub refresh_tooltip: String,
    pub checking_tooltip: String,
    pub loading_title: String,
    pub status_title: String,
}

pub struct EvidencePageFrameInit {
    pub message_catalog: Rc<MessageCatalog>,
    pub toast_overlay: adw::ToastOverlay,
    pub page_texts: EvidencePageTexts,
    pub content_groups: Vec<adw::PreferencesGroup>,
}

pub struct EvidencePageFrame<StepAction: StepActionButton> {
    message_catalog: Rc<MessageCatalog>,
    toaster: Toaster,
    evidence_refresh: EvidenceRefresh,
    first_load: FirstLoad,
    status_rows: FactoryVecDeque<TimelineStepRow<StepAction>>,
}

#[derive(Debug)]
pub enum EvidencePageFrameInput<StepAction> {
    EvidenceUpdated(EvidenceUpdate),
    StepsChanged(Vec<TimelineStep<StepAction>>),
    RefreshClicked,
    StepRowAnswered(TimelineStepRowOutput<StepAction>),
}

#[derive(Debug)]
pub enum EvidencePageFrameOutput<StepAction> {
    RefreshRequested,
    ActionChosen(StepAction),
}

#[relm4::component(pub)]
impl<StepAction: StepActionButton> Component for EvidencePageFrame<StepAction> {
    type Init = EvidencePageFrameInit;
    type Input = EvidencePageFrameInput<StepAction>;
    type Output = EvidencePageFrameOutput<StepAction>;
    type CommandOutput = ();

    view! {
        adw::ToolbarView {
            add_top_bar = &adw::HeaderBar {
                pack_end = &gtk::Stack {
                    add_named[Some(IDLE_PAGE_NAME)] = &gtk::Button {
                        set_icon_name: "view-refresh-symbolic",
                        set_tooltip_text: Some(&page_texts.refresh_tooltip),
                        connect_clicked => EvidencePageFrameInput::RefreshClicked,
                    },
                    add_named[Some(BUSY_PAGE_NAME)] = &adw::Spinner {
                        set_halign: gtk::Align::Center,
                        set_valign: gtk::Align::Center,
                        set_tooltip_text: Some(&page_texts.checking_tooltip),
                    },
                    #[watch]
                    set_visible_child_name: busy_page_name(model.evidence_refresh.is_running()),
                },
            },

            #[wrap(Some)]
            set_content = &gtk::Stack {
                #[local_ref]
                add_named[Some(LOADING_PAGE_NAME)] = status_loading_page -> adw::StatusPage {},
                #[local_ref]
                add_named[Some(LOADED_PAGE_NAME)] = content_page -> adw::PreferencesPage {},
                #[watch]
                set_visible_child_name: model.first_load.shown_page_name(),
            },
        }
    }

    fn init(
        EvidencePageFrameInit {
            message_catalog,
            toast_overlay,
            page_texts,
            content_groups,
        }: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = Self {
            message_catalog,
            toaster: Toaster::new(&toast_overlay),
            evidence_refresh: EvidenceRefresh::NothingRunning,
            first_load: FirstLoad::StillLoading,
            status_rows: FactoryVecDeque::builder()
                .launch(
                    adw::PreferencesGroup::builder()
                        .title(&page_texts.status_title)
                        .build(),
                )
                .forward(
                    sender.input_sender(),
                    EvidencePageFrameInput::StepRowAnswered,
                ),
        };
        let content_page = &adw::PreferencesPage::new();
        content_page.add(model.status_rows.widget());
        content_groups
            .iter()
            .for_each(|content_group| content_page.add(content_group));
        let status_loading_page = &loading_status_page(&page_texts.loading_title);
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        frame_input: Self::Input,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        match frame_input {
            EvidencePageFrameInput::EvidenceUpdated(EvidenceUpdate::RefreshChanged(
                evidence_refresh,
            )) => self.evidence_refresh = evidence_refresh,
            EvidencePageFrameInput::EvidenceUpdated(EvidenceUpdate::Gathered(
                gathered_evidence,
            )) => self.first_load = FirstLoad::from(&gathered_evidence),
            EvidencePageFrameInput::StepsChanged(timeline_steps) => {
                show_timeline_steps(&self.message_catalog, &mut self.status_rows, timeline_steps);
            }
            EvidencePageFrameInput::RefreshClicked => {
                let _page_closed = sender.output(EvidencePageFrameOutput::RefreshRequested);
            }
            EvidencePageFrameInput::StepRowAnswered(TimelineStepRowOutput::ActionChosen(
                chosen_action,
            )) => {
                let _page_closed =
                    sender.output(EvidencePageFrameOutput::ActionChosen(chosen_action));
            }
            EvidencePageFrameInput::StepRowAnswered(TimelineStepRowOutput::CopyRequested(
                copied_command,
            )) => copy_command_to_clipboard(
                root,
                &self.toaster,
                &self.message_catalog,
                &copied_command,
            ),
        }
    }
}

use std::rc::Rc;

use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller,
    abstractions::Toaster, adw,
};

use crate::{
    application_window::protection_evidence_refresh::{
        EvidenceRefreshRequested, EvidenceUpdate, GatheredEvidence,
    },
    findings::trusted_detections_page::{
        scan_exclusions_section::scan_exclusions_group::{
            ScanExclusionsSection, ScanExclusionsSectionInit,
        },
        trusted_detections_presentation::{
            TrustedDetectionsStepAction, trusted_detections_status_steps,
        },
        trusted_detections_section::trusted_detections_group::{
            TrustedDetectionsSection, TrustedDetectionsSectionInit, TrustedDetectionsSectionOutput,
        },
    },
    host_services::desktop::{flatpak_sandbox::SandboxKind, locale_formatting::MomentFormatters},
    shared_widgets::{
        evidence_page_frame::{
            EvidencePageFrame, EvidencePageFrameInit, EvidencePageFrameInput,
            EvidencePageFrameOutput, EvidencePageTexts,
        },
        plain_toast::plain_text_toast,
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

pub struct TrustedDetectionsPage {
    message_catalog: Rc<MessageCatalog>,
    toaster: Toaster,
    evidence_frame: Controller<EvidencePageFrame<TrustedDetectionsStepAction>>,
    _trusted_detections_section: Controller<TrustedDetectionsSection>,
    _scan_exclusions_section: Controller<ScanExclusionsSection>,
    trust_changes_group: Controller<SystemChangesGroup>,
}

#[derive(Debug)]
pub enum TrustedDetectionsPageInput {
    RefreshRequested,
    EvidenceUpdated(EvidenceUpdate),
    ToastRequested(String),
    TrustListChanged,
}

impl From<EvidenceUpdate> for TrustedDetectionsPageInput {
    fn from(evidence_update: EvidenceUpdate) -> Self {
        Self::EvidenceUpdated(evidence_update)
    }
}

impl From<EvidencePageFrameOutput<TrustedDetectionsStepAction>> for TrustedDetectionsPageInput {
    fn from(frame_output: EvidencePageFrameOutput<TrustedDetectionsStepAction>) -> Self {
        match frame_output {
            EvidencePageFrameOutput::RefreshRequested => Self::RefreshRequested,
            EvidencePageFrameOutput::ActionChosen(chosen_action) => match chosen_action {},
        }
    }
}

impl From<TrustedDetectionsSectionOutput> for TrustedDetectionsPageInput {
    fn from(trusted_output: TrustedDetectionsSectionOutput) -> Self {
        match trusted_output {
            TrustedDetectionsSectionOutput::ToastRequested(toast_text) => {
                Self::ToastRequested(toast_text)
            }
            TrustedDetectionsSectionOutput::TrustListChanged => Self::TrustListChanged,
        }
    }
}

impl TrustedDetectionsPage {
    fn show_status_steps(&self, gathered_evidence: &GatheredEvidence) {
        let GatheredEvidence::Gathered {
            protection_evidence,
            ..
        } = gathered_evidence
        else {
            return;
        };
        self.evidence_frame
            .emit(EvidencePageFrameInput::StepsChanged(
                trusted_detections_status_steps(
                    &self.message_catalog,
                    &protection_evidence.trust_list,
                ),
            ));
    }
}

pub struct TrustedDetectionsPageInit {
    pub message_catalog: Rc<MessageCatalog>,
    pub sandbox_kind: SandboxKind,
    pub moment_formatters: Rc<MomentFormatters>,
}

#[relm4::component(pub)]
impl Component for TrustedDetectionsPage {
    type Init = TrustedDetectionsPageInit;
    type Input = TrustedDetectionsPageInput;
    type Output = EvidenceRefreshRequested;
    type CommandOutput = ();

    view! {
        adw::ToastOverlay {
            set_child: Some(model.evidence_frame.widget()),
        }
    }

    fn init(
        TrustedDetectionsPageInit {
            message_catalog,
            sandbox_kind,
            moment_formatters,
        }: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let trusted_detections_section = TrustedDetectionsSection::builder()
            .launch(TrustedDetectionsSectionInit {
                message_catalog: Rc::clone(&message_catalog),
                sandbox_kind,
                moment_formatters: Rc::clone(&moment_formatters),
            })
            .forward(sender.input_sender(), TrustedDetectionsPageInput::from);
        let scan_exclusions_section = ScanExclusionsSection::builder()
            .launch(ScanExclusionsSectionInit {
                message_catalog: Rc::clone(&message_catalog),
            })
            .detach();
        let trust_changes_group = SystemChangesGroup::builder()
            .launch(SystemChangesGroupInit {
                message_catalog: Rc::clone(&message_catalog),
                moment_formatters,
                audit_topic: AuditTopic::TrustChanges,
                group_description:
                    translated_messages::findings::files_trusted_detections_description(
                        &message_catalog,
                    ),
                empty_title: translated_messages::findings::no_trusted_detections_title(
                    &message_catalog,
                ),
            })
            .detach();
        let evidence_frame = EvidencePageFrame::builder()
            .launch(EvidencePageFrameInit {
                message_catalog: Rc::clone(&message_catalog),
                toast_overlay: root.clone(),
                page_texts: EvidencePageTexts {
                    refresh_tooltip: translated_messages::findings::check_again_trusted_tooltip(
                        &message_catalog,
                    ),
                    checking_tooltip: translated_messages::findings::checking_trusted_tooltip(
                        &message_catalog,
                    ),
                    loading_title: translated_messages::findings::checking_trusted_detections(
                        &message_catalog,
                    ),
                    status_title: translated_messages::findings::status_title(&message_catalog),
                },
                content_groups: vec![
                    trusted_detections_section.widget().clone(),
                    scan_exclusions_section.widget().clone(),
                    trust_changes_group.widget().clone(),
                ],
            })
            .forward(sender.input_sender(), TrustedDetectionsPageInput::from);
        let model = Self {
            message_catalog,
            toaster: Toaster::new(&root),
            evidence_frame,
            _trusted_detections_section: trusted_detections_section,
            _scan_exclusions_section: scan_exclusions_section,
            trust_changes_group,
        };
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        page_input: TrustedDetectionsPageInput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match page_input {
            TrustedDetectionsPageInput::RefreshRequested => {
                let _shell_closed = sender.output(EvidenceRefreshRequested);
            }
            TrustedDetectionsPageInput::EvidenceUpdated(evidence_update) => {
                self.evidence_frame
                    .emit(EvidencePageFrameInput::EvidenceUpdated(
                        evidence_update.clone(),
                    ));
                if let EvidenceUpdate::Gathered(gathered_evidence) = evidence_update {
                    self.show_status_steps(&gathered_evidence);
                    self.trust_changes_group
                        .emit(SystemChangesGroupInput::ReloadRequested);
                }
            }
            TrustedDetectionsPageInput::ToastRequested(toast_text) => {
                self.toaster.add_toast(plain_text_toast(&toast_text));
            }
            TrustedDetectionsPageInput::TrustListChanged => {
                self.trust_changes_group
                    .emit(SystemChangesGroupInput::ReloadRequested);
                let _shell_closed = sender.output(EvidenceRefreshRequested);
            }
        }
    }
}

#[cfg(test)]
mod trusted_detections_component_tests {
    use super::*;

    #[test]
    fn trusted_detections_requests_become_page_inputs() {
        assert!(matches!(
            TrustedDetectionsPageInput::from(TrustedDetectionsSectionOutput::ToastRequested(
                "Removed".to_owned()
            )),
            TrustedDetectionsPageInput::ToastRequested(_)
        ));
        assert!(matches!(
            TrustedDetectionsPageInput::from(TrustedDetectionsSectionOutput::TrustListChanged),
            TrustedDetectionsPageInput::TrustListChanged
        ));
    }
}

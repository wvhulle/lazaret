use std::rc::Rc;

use relm4::{
    Component, ComponentParts, ComponentSender, abstractions::Toaster, adw, adw::prelude::*, gtk,
    gtk::gio, prelude::FactoryVecDeque,
};

use crate::{
    application_window::{
        application_actions::ONLINE_SERVICES_ACTION,
        protection_evidence_refresh::{EvidenceRefresh, EvidenceUpdate, GatheredEvidence},
    },
    host_services::{
        clamav_programs::{
            database_directory_status::DatabaseFolderReadFailure,
            distribution_install_guides::{DistributionFamily, detect_distribution_family},
        },
        clamav_scanner::scanner_output_parser::sanitize_scanner_line,
        desktop::flatpak_sandbox::SandboxKind,
    },
    shared_widgets::{
        loading_indicators::{BUSY_PAGE_NAME, IDLE_PAGE_NAME, busy_page_name},
        step_timeline::copied_command::copy_command_to_clipboard,
    },
    signatures::signature_sources_page::{
        signature_source_checks::{audit_checks_of, read_signature_file_names},
        signature_sources_presentation::{
            SourceChecks, abuse_ch_key_needs_attention, abuse_ch_key_subtitle,
        },
        source_check_row::{AuditCheckKind, AuditCheckRow, AuditCheckRowOutput, audit_check_row},
    },
    translated_messages,
    translated_messages::MessageCatalog,
};

pub struct SignatureSourcesPage {
    pub message_catalog: Rc<MessageCatalog>,
    sandbox_kind: SandboxKind,
    toaster: Toaster,
    check_rows: FactoryVecDeque<AuditCheckRow>,
    source_checks: SourceChecks,
    distribution_family: DistributionFamily,
    evidence_refresh: EvidenceRefresh,
    gathered_evidence: GatheredEvidence,
}

#[derive(Debug)]
pub enum SignatureSourcesPageInput {
    RefreshRequested,
    EvidenceRefreshChanged(EvidenceRefresh),
    EvidenceGathered(GatheredEvidence),
    GuidanceRequested(AuditCheckRowOutput),
    DocumentationOpenFailed(gtk::glib::Error),
}

impl From<EvidenceUpdate> for SignatureSourcesPageInput {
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
pub enum SignatureSourcesPageCommand {
    SignatureFilesRead(Result<Vec<String>, DatabaseFolderReadFailure>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignatureSourcesPageOutput {
    EvidenceRefreshRequested,
}

impl SignatureSourcesPage {
    fn start_source_checks(&mut self, sender: &ComponentSender<Self>) {
        let sandbox_kind = self.sandbox_kind;
        self.source_checks = SourceChecks::ChecksRunning;
        sender.oneshot_command(async move {
            SignatureSourcesPageCommand::SignatureFilesRead(
                read_signature_file_names(sandbox_kind).await,
            )
        });
    }

    fn show_check_rows(&mut self, shown_kinds: Vec<AuditCheckKind>) {
        let message_catalog = Rc::clone(&self.message_catalog);
        let mut row_guard = self.check_rows.guard();
        row_guard.clear();
        shown_kinds.into_iter().for_each(|check_kind| {
            row_guard.push_back(audit_check_row(&message_catalog, check_kind));
        });
    }

    fn page_busy(&self) -> bool {
        self.source_checks.checks_running() || self.evidence_refresh.is_running()
    }

    fn open_documentation(
        documentation_url: &str,
        sender: &ComponentSender<Self>,
        root: &adw::ToastOverlay,
    ) {
        let failure_sender = sender.clone();
        let parent_window = root.root().and_downcast::<gtk::Window>();
        gtk::UriLauncher::new(documentation_url).launch(
            parent_window.as_ref(),
            gio::Cancellable::NONE,
            move |launch_outcome| {
                if let Err(launch_failure) = launch_outcome {
                    failure_sender.input(SignatureSourcesPageInput::DocumentationOpenFailed(
                        launch_failure,
                    ));
                }
            },
        );
    }
}

pub struct SignatureSourcesPageInit {
    pub sandbox_kind: SandboxKind,
    pub message_catalog: Rc<MessageCatalog>,
}

#[relm4::component(pub)]
impl Component for SignatureSourcesPage {
    type Init = SignatureSourcesPageInit;
    type Input = SignatureSourcesPageInput;
    type Output = SignatureSourcesPageOutput;
    type CommandOutput = SignatureSourcesPageCommand;

    view! {
        adw::ToastOverlay {
            #[wrap(Some)]
            set_child = &adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {
                    pack_end = &gtk::Stack {
                        add_named[Some(IDLE_PAGE_NAME)] = &gtk::Button {
                            set_icon_name: "view-refresh-symbolic",
                            set_tooltip_text: Some(&translated_messages::signatures::check_again_signature_tooltip(&model.message_catalog)),
                            connect_clicked => SignatureSourcesPageInput::RefreshRequested,
                        },
                        add_named[Some(BUSY_PAGE_NAME)] = &adw::Spinner {
                            set_halign: gtk::Align::Center,
                            set_valign: gtk::Align::Center,
                            set_tooltip_text: Some(&translated_messages::signatures::checking_signature_tooltip(&model.message_catalog)),
                        },
                        #[watch]
                        set_visible_child_name: busy_page_name(model.page_busy()),
                    },
                },

                #[wrap(Some)]
                set_content = &adw::PreferencesPage {
                    add = &adw::PreferencesGroup {
                        set_description: Some(&translated_messages::signatures::clamav_malware_signatures_description(&model.message_catalog)),
                    },

                    #[local_ref]
                    add = source_group -> adw::PreferencesGroup {
                        set_title: &translated_messages::signatures::sources_title(&model.message_catalog),
                        #[wrap(Some)]
                        set_header_suffix = &gtk::Image {
                            set_valign: gtk::Align::Center,
                            #[watch]
                            set_icon_name: Some(model.source_checks.overall_status().status_icon_name()),
                            #[watch]
                            set_tooltip_text: Some(&model.source_checks.overall_status().status_label(&model.message_catalog)),
                            #[watch]
                            set_css_classes: &[model.source_checks.overall_status().status_style_class()],
                        },
                    },

                    add = &adw::PreferencesGroup {
                        set_title: &translated_messages::signatures::abuse_ch_key_title(&model.message_catalog),
                        set_description: Some(&translated_messages::signatures::abuse_ch_key_uses(&model.message_catalog)),

                        adw::ActionRow {
                            set_title: &translated_messages::signatures::abuse_ch_auth_title(&model.message_catalog),
                            set_use_markup: false,
                            #[watch]
                            set_subtitle: &abuse_ch_key_subtitle(&model.message_catalog, &model.gathered_evidence),
                            set_activatable: true,
                            set_action_name: Some(ONLINE_SERVICES_ACTION),
                            add_suffix = &gtk::Image {
                                set_icon_name: Some("dialog-warning-symbolic"),
                                add_css_class: "warning",
                                #[watch]
                                set_visible: abuse_ch_key_needs_attention(&model.gathered_evidence),
                            },
                            add_suffix = &gtk::Image { set_icon_name: Some("go-next-symbolic") },
                        },
                    },

                },
            },
        }
    }

    fn init(
        SignatureSourcesPageInit {
            sandbox_kind,
            message_catalog,
        }: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let mut model = Self {
            message_catalog,
            sandbox_kind,
            toaster: Toaster::new(&root),
            check_rows: FactoryVecDeque::builder()
                .launch(adw::PreferencesGroup::default())
                .forward(
                    sender.input_sender(),
                    SignatureSourcesPageInput::GuidanceRequested,
                ),
            source_checks: SourceChecks::ChecksRunning,
            distribution_family: detect_distribution_family(sandbox_kind),
            evidence_refresh: EvidenceRefresh::NothingRunning,
            gathered_evidence: GatheredEvidence::NotGatheredYet,
        };
        model.show_check_rows(vec![AuditCheckKind::CheckingPlaceholder]);
        model.start_source_checks(&sender);
        let source_group = &model.check_rows.widget().clone();
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        page_input: SignatureSourcesPageInput,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        let message_catalog = Rc::clone(&self.message_catalog);
        match page_input {
            SignatureSourcesPageInput::RefreshRequested => {
                self.start_source_checks(&sender);
                let _shell_closed =
                    sender.output(SignatureSourcesPageOutput::EvidenceRefreshRequested);
            }
            SignatureSourcesPageInput::EvidenceRefreshChanged(evidence_refresh) => {
                self.evidence_refresh = evidence_refresh;
            }
            SignatureSourcesPageInput::EvidenceGathered(gathered_evidence) => {
                self.gathered_evidence = gathered_evidence;
            }
            SignatureSourcesPageInput::GuidanceRequested(
                AuditCheckRowOutput::CopyCommandRequested(copied_command),
            ) => {
                copy_command_to_clipboard(root, &self.toaster, &message_catalog, &copied_command);
            }
            SignatureSourcesPageInput::GuidanceRequested(
                AuditCheckRowOutput::DocumentationRequested(documentation_url),
            ) => Self::open_documentation(documentation_url, &sender, root),
            SignatureSourcesPageInput::DocumentationOpenFailed(launch_failure) => {
                self.toaster.add_toast(
                    adw::Toast::builder()
                        .title(
                            translated_messages::signatures::not_open_documentation_title(
                                &message_catalog,
                                sanitize_scanner_line(launch_failure.message()),
                            ),
                        )
                        .use_markup(false)
                        .build(),
                );
            }
        }
    }

    fn update_cmd(
        &mut self,
        page_command: SignatureSourcesPageCommand,
        _sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match page_command {
            SignatureSourcesPageCommand::SignatureFilesRead(file_names_read) => {
                let finished_checks = audit_checks_of(
                    &self.message_catalog,
                    file_names_read,
                    self.distribution_family,
                );
                self.show_check_rows(
                    finished_checks
                        .iter()
                        .cloned()
                        .map(AuditCheckKind::CheckShown)
                        .collect(),
                );
                self.source_checks = SourceChecks::ChecksFinished(finished_checks);
            }
        }
    }
}

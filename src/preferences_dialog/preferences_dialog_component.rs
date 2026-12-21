use std::rc::Rc;

use relm4::{
    Component, ComponentParts, ComponentSender, adw,
    adw::prelude::*,
    prelude::{ComponentController, Controller, FactoryVecDeque},
};
use tracing::warn;

use crate::{
    host_services::{
        clamav_config::typed_setting_values::TypedSettingValue,
        desktop::{
            file_manager_actions::SUPPORTED_FILE_MANAGERS,
            flatpak_sandbox::{SandboxKind, request_background_autostart},
            locale_formatting::MomentFormatters,
            preference_keys::PreferenceKey,
        },
        threat_intel::service_key_storage::ThreatIntelService,
    },
    preferences_dialog::{
        file_manager_row::{FileManagerRow, FileManagerRowInit},
        service_key_section::{ServiceKeySection, ServiceKeySectionInit, ServiceKeySectionOutput},
    },
    shared_widgets::setting_row::preference_rows_group::{
        PreferenceApplyMode, PreferenceRowSpec, PreferenceRowsGroup, PreferenceRowsInit,
        PreferenceRowsOutput,
    },
    translated_messages,
    translated_messages::MessageCatalog,
};

pub const ONLINE_SERVICES_PAGE_NAME: &str = "online-services";

pub struct PreferencesDialog {
    pub message_catalog: Rc<MessageCatalog>,
    sandbox_kind: SandboxKind,
    window_behavior_rows: Controller<PreferenceRowsGroup>,
    file_manager_rows: FactoryVecDeque<FileManagerRow>,
    abuse_ch_section: Controller<ServiceKeySection>,
    virustotal_section: Controller<ServiceKeySection>,
}

#[derive(Debug)]
pub enum PreferencesDialogInput {
    PreferenceStored {
        preference_key: PreferenceKey,
        stored_value: TypedSettingValue,
    },
    StoredServiceKeyChanged,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreferencesDialogOutput {
    StoredServiceKeyChanged,
}

const fn dialog_input_for_key_output(
    key_output: ServiceKeySectionOutput,
) -> PreferencesDialogInput {
    match key_output {
        ServiceKeySectionOutput::StoredKeyChanged => {
            PreferencesDialogInput::StoredServiceKeyChanged
        }
    }
}

#[derive(Debug)]
pub enum PreferencesDialogCommand {
    AutostartRequestFinished(zbus::Result<()>),
}

fn dialog_input_for_preference_output(
    preference_output: PreferenceRowsOutput,
) -> PreferencesDialogInput {
    match preference_output {
        PreferenceRowsOutput::PreferenceStored {
            preference_key,
            stored_value,
        } => PreferencesDialogInput::PreferenceStored {
            preference_key,
            stored_value,
        },
    }
}

fn window_behavior_row_specs(message_catalog: &MessageCatalog) -> Vec<PreferenceRowSpec> {
    vec![
        PreferenceRowSpec {
            preference_key: PreferenceKey::CloseAction,
            setting_title: translated_messages::preferences::closing_window_title(message_catalog),
            setting_description: String::new(),
        },
        PreferenceRowSpec {
            preference_key: PreferenceKey::StartInBackground,
            setting_title: translated_messages::preferences::start_background_title(
                message_catalog,
            ),
            setting_description:
                translated_messages::preferences::launch_background_without_subtitle(
                    message_catalog,
                ),
        },
        PreferenceRowSpec {
            preference_key: PreferenceKey::NotificationsEnabled,
            setting_title: translated_messages::preferences::desktop_notifications_title(
                message_catalog,
            ),
            setting_description:
                translated_messages::preferences::notify_detections_finished_subtitle(
                    message_catalog,
                ),
        },
    ]
}

pub struct PreferencesDialogInit {
    pub message_catalog: Rc<MessageCatalog>,
    pub sandbox_kind: SandboxKind,
    pub moment_formatters: Rc<MomentFormatters>,
}

#[relm4::component(pub)]
impl Component for PreferencesDialog {
    type Init = PreferencesDialogInit;
    type Input = PreferencesDialogInput;
    type Output = PreferencesDialogOutput;
    type CommandOutput = PreferencesDialogCommand;

    view! {
        adw::PreferencesDialog {
            set_title: &translated_messages::preferences::dialog_title(&model.message_catalog),
            set_search_enabled: true,

            add = &adw::PreferencesPage {
                set_title: &translated_messages::preferences::general_title(&model.message_catalog),
                set_icon_name: Some("preferences-system-symbolic"),

                #[local_ref]
                window_behavior_group -> adw::PreferencesGroup {
                    set_title: &translated_messages::preferences::window_behavior_title(&model.message_catalog),
                    set_description: Some(&translated_messages::preferences::detection_alerts_work_description(&model.message_catalog)),
                },

                #[local_ref]
                file_manager_group -> adw::PreferencesGroup {
                    set_title: &translated_messages::preferences::file_manager_integration_title(&model.message_catalog),
                    set_description: Some(&translated_messages::preferences::add_context_menu_description(&model.message_catalog)),
                    set_visible: sandbox_kind == SandboxKind::HostSystem,
                },
            },

            add = &adw::PreferencesPage {
                set_name: Some(ONLINE_SERVICES_PAGE_NAME),
                set_title: &translated_messages::preferences::online_services_title(&model.message_catalog),
                set_icon_name: Some("network-server-symbolic"),
                set_description: &translated_messages::preferences::online_services_summary(&model.message_catalog),

                adw::PreferencesGroup {
                    set_title: "CIRCL hashlookup",
                    set_description: Some(&translated_messages::preferences::circl_receives_summary(&model.message_catalog)),
                },

                #[local_ref]
                abuse_ch_group -> adw::PreferencesGroup {},

                #[local_ref]
                virustotal_group -> adw::PreferencesGroup {},

                adw::PreferencesGroup {
                    set_title: "ClamAV (Cisco Talos)",
                    set_description: Some(&translated_messages::preferences::talos_receives_summary(&model.message_catalog)),
                },
            },

        }
    }

    fn init(
        PreferencesDialogInit {
            message_catalog,
            sandbox_kind,
            moment_formatters,
        }: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let mut file_manager_rows = FactoryVecDeque::builder()
            .launch(adw::PreferencesGroup::default())
            .detach();
        if sandbox_kind == SandboxKind::HostSystem {
            let mut row_guard = file_manager_rows.guard();
            SUPPORTED_FILE_MANAGERS
                .into_iter()
                .for_each(|file_manager| {
                    row_guard.push_back(FileManagerRowInit {
                        message_catalog: Rc::clone(&message_catalog),
                        file_manager,
                        sandbox_kind,
                    });
                });
        }
        let model = Self {
            message_catalog: Rc::clone(&message_catalog),
            sandbox_kind,
            window_behavior_rows: PreferenceRowsGroup::builder()
                .launch(PreferenceRowsInit {
                    message_catalog: Rc::clone(&message_catalog),
                    moment_formatters,
                    row_specs: window_behavior_row_specs(&message_catalog),
                    apply_mode: PreferenceApplyMode::AppliesImmediately,
                })
                .forward(sender.input_sender(), dialog_input_for_preference_output),
            file_manager_rows,
            abuse_ch_section: ServiceKeySection::builder()
                .launch(ServiceKeySectionInit {
                    threat_intel_service: ThreatIntelService::AbuseChService,
                    message_catalog: Rc::clone(&message_catalog),
                })
                .forward(sender.input_sender(), dialog_input_for_key_output),
            virustotal_section: ServiceKeySection::builder()
                .launch(ServiceKeySectionInit {
                    threat_intel_service: ThreatIntelService::VirusTotalService,
                    message_catalog,
                })
                .forward(sender.input_sender(), dialog_input_for_key_output),
        };
        let window_behavior_group = model.window_behavior_rows.widget();
        let file_manager_group = model.file_manager_rows.widget();
        let abuse_ch_group = model.abuse_ch_section.widget();
        let virustotal_group = model.virustotal_section.widget();
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update(
        &mut self,
        dialog_input: PreferencesDialogInput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        let sandbox_kind = self.sandbox_kind;
        match dialog_input {
            PreferencesDialogInput::PreferenceStored {
                preference_key: PreferenceKey::StartInBackground,
                stored_value: TypedSettingValue::BooleanValue(switch_position),
            } => {
                if sandbox_kind == SandboxKind::FlatpakSandbox {
                    let start_in_background = switch_position.is_switched_on();
                    sender.oneshot_command(async move {
                        PreferencesDialogCommand::AutostartRequestFinished(
                            request_background_autostart(start_in_background).await,
                        )
                    });
                }
            }
            PreferencesDialogInput::PreferenceStored { .. } => {}
            PreferencesDialogInput::StoredServiceKeyChanged => {
                let _shell_closed = sender.output(PreferencesDialogOutput::StoredServiceKeyChanged);
            }
        }
    }

    fn update_cmd(
        &mut self,
        dialog_command: PreferencesDialogCommand,
        _sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match dialog_command {
            PreferencesDialogCommand::AutostartRequestFinished(Ok(())) => {}
            PreferencesDialogCommand::AutostartRequestFinished(Err(portal_failure)) => {
                warn!(error = %portal_failure, "the Background portal refused autostart");
            }
        }
    }
}

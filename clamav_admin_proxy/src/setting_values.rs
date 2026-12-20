use std::collections::BTreeMap;

use clamd_configuration::tunable_record::{TunableSettingName, TunableSettings};
use serde::{Deserialize, Serialize};
use zbus::{OwnedVariant, Str, Type, Variant};

use crate::AdminRequestError;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Type)]
#[zbus(signature = "a{sv}")]
#[serde(transparent)]
pub struct SettingValues(BTreeMap<String, OwnedVariant>);

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum SettingValuesRefusal {
    #[error("the settings could not be encoded: {0}")]
    SettingsNotEncodable(#[from] toml::ser::Error),
    #[error("the settings did not encode as a table of setting names")]
    SettingsNotATable,
    #[error("a setting value is neither a switch, a number, a text nor a list of texts")]
    ValueKindUnsupported,
    #[error("a list of setting values could not be sent: {0}")]
    ValueListNotSendable(#[from] zbus::Error),
    #[error("a setting name is not one of the tunable settings")]
    SettingNotTunable,
    #[error("a setting value is not valid for its setting: {0}")]
    SettingValueInvalid(#[from] toml::de::Error),
}

impl From<SettingValuesRefusal> for AdminRequestError {
    fn from(values_refusal: SettingValuesRefusal) -> Self {
        match values_refusal {
            SettingValuesRefusal::SettingNotTunable => Self::SettingNotTunable,
            SettingValuesRefusal::SettingsNotEncodable(_)
            | SettingValuesRefusal::SettingsNotATable
            | SettingValuesRefusal::ValueKindUnsupported
            | SettingValuesRefusal::ValueListNotSendable(_)
            | SettingValuesRefusal::SettingValueInvalid(_) => Self::SettingValueInvalid,
        }
    }
}

impl From<BTreeMap<String, OwnedVariant>> for SettingValues {
    fn from(setting_variants: BTreeMap<String, OwnedVariant>) -> Self {
        Self(setting_variants)
    }
}

fn text_of_toml(list_element: toml::Value) -> Result<String, SettingValuesRefusal> {
    match list_element {
        toml::Value::String(element_text) => Ok(element_text),
        toml::Value::Integer(_)
        | toml::Value::Float(_)
        | toml::Value::Boolean(_)
        | toml::Value::Datetime(_)
        | toml::Value::Array(_)
        | toml::Value::Table(_) => Err(SettingValuesRefusal::ValueKindUnsupported),
    }
}

fn variant_of_toml(setting_value: toml::Value) -> Result<OwnedVariant, SettingValuesRefusal> {
    match setting_value {
        toml::Value::Boolean(switch_state) => Ok(OwnedVariant::from(switch_state)),
        toml::Value::Integer(setting_number) => Ok(OwnedVariant::from(setting_number)),
        toml::Value::String(setting_text) => Ok(OwnedVariant::from(Str::from(setting_text))),
        toml::Value::Array(list_elements) => {
            let element_texts = list_elements
                .into_iter()
                .map(text_of_toml)
                .collect::<Result<Vec<_>, _>>()?;
            Ok(OwnedVariant::try_from(Variant::from(element_texts))?)
        }
        toml::Value::Float(_) | toml::Value::Datetime(_) | toml::Value::Table(_) => {
            Err(SettingValuesRefusal::ValueKindUnsupported)
        }
    }
}

fn toml_of_text_variant(list_element: &Variant<'_>) -> Result<toml::Value, SettingValuesRefusal> {
    match list_element {
        Variant::Str(element_text) => Ok(toml::Value::String(element_text.to_string())),
        _ => Err(SettingValuesRefusal::ValueKindUnsupported),
    }
}

fn toml_of_variant(setting_variant: &Variant<'_>) -> Result<toml::Value, SettingValuesRefusal> {
    match setting_variant {
        Variant::Bool(switch_state) => Ok(toml::Value::Boolean(*switch_state)),
        Variant::I64(setting_number) => Ok(toml::Value::Integer(*setting_number)),
        Variant::Str(setting_text) => Ok(toml::Value::String(setting_text.to_string())),
        Variant::Array(list_elements) => list_elements
            .iter()
            .map(toml_of_text_variant)
            .collect::<Result<Vec<_>, _>>()
            .map(toml::Value::Array),
        _ => Err(SettingValuesRefusal::ValueKindUnsupported),
    }
}

impl TryFrom<&TunableSettings> for SettingValues {
    type Error = SettingValuesRefusal;

    fn try_from(tunable_settings: &TunableSettings) -> Result<Self, Self::Error> {
        let toml::Value::Table(setting_table) = toml::Value::try_from(tunable_settings)? else {
            return Err(SettingValuesRefusal::SettingsNotATable);
        };
        setting_table
            .into_iter()
            .map(|(setting_name, setting_value)| {
                variant_of_toml(setting_value)
                    .map(|setting_variant| (setting_name, setting_variant))
            })
            .collect::<Result<BTreeMap<_, _>, _>>()
            .map(Self)
    }
}

impl TryFrom<SettingValues> for TunableSettings {
    type Error = SettingValuesRefusal;

    fn try_from(setting_values: SettingValues) -> Result<Self, Self::Error> {
        let setting_table = setting_values
            .0
            .iter()
            .map(|(setting_name, setting_variant)| {
                setting_name
                    .parse::<TunableSettingName>()
                    .map_err(|_unknown_name| SettingValuesRefusal::SettingNotTunable)?;
                toml_of_variant(setting_variant)
                    .map(|setting_value| (setting_name.clone(), setting_value))
            })
            .collect::<Result<toml::Table, _>>()?;
        Ok(toml::Value::Table(setting_table).try_into()?)
    }
}

#[cfg(test)]
mod setting_values_tests {
    use clamd_configuration::merged_clamd_config::requested_settings_in;
    use zbus::wire::{LE, serialized::Context, to_bytes};

    use super::*;

    fn requested_settings(request_text: &str) -> TunableSettings {
        let Ok(config_lines) = request_text.parse();
        requested_settings_in(&config_lines).expect("typed request")
    }

    fn round_trip(request_text: &str) -> TunableSettings {
        let setting_values =
            SettingValues::try_from(&requested_settings(request_text)).expect("setting values");
        let encoded_values =
            to_bytes(Context::new(LE, 0), &setting_values).expect("encoded setting values");
        let decoded_values: SettingValues = encoded_values
            .deserialize()
            .expect("decoded setting values")
            .0;
        TunableSettings::try_from(decoded_values).expect("tunable settings")
    }

    #[test]
    fn setting_values_travel_as_a_dictionary_of_variants() {
        assert_eq!(SettingValues::SIGNATURE, "a{sv}");
    }

    #[test]
    fn a_switch_survives_the_round_trip() {
        assert_eq!(
            round_trip("OnAccessPrevention yes\n"),
            requested_settings("OnAccessPrevention yes\n")
        );
    }

    #[test]
    fn a_size_survives_the_round_trip() {
        assert_eq!(
            round_trip("OnAccessMaxFileSize 200M\n"),
            requested_settings("OnAccessMaxFileSize 200M\n")
        );
    }

    #[test]
    fn a_count_survives_the_round_trip() {
        assert_eq!(
            round_trip("MaxThreads 8\n"),
            requested_settings("MaxThreads 8\n")
        );
    }

    #[test]
    fn a_path_list_survives_the_round_trip() {
        let path_request = "OnAccessIncludePath /home\nOnAccessIncludePath /srv\n";
        assert_eq!(round_trip(path_request), requested_settings(path_request));
    }

    #[test]
    fn an_unknown_setting_name_is_not_tunable() {
        let setting_values = SettingValues::from(BTreeMap::from([(
            "VirusEvent".to_owned(),
            OwnedVariant::from(Str::from("/bin/sh")),
        )]));
        assert!(matches!(
            TunableSettings::try_from(setting_values),
            Err(SettingValuesRefusal::SettingNotTunable)
        ));
    }

    #[test]
    fn a_value_of_the_wrong_kind_is_invalid() {
        let setting_values = SettingValues::from(BTreeMap::from([(
            "MaxThreads".to_owned(),
            OwnedVariant::from(Str::from("many")),
        )]));
        assert!(matches!(
            TunableSettings::try_from(setting_values),
            Err(SettingValuesRefusal::SettingValueInvalid(_))
        ));
    }
}

use serde::{Deserialize, Serialize};
use zbus::Type;

use crate::{AdminRequestError, SettingValues};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
#[zbus(signature = "s")]
#[serde(rename_all = "kebab-case")]
pub enum SettingsAnswer {
    Applied,
    RolledBack,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
#[zbus(signature = "s")]
#[serde(rename_all = "kebab-case")]
pub enum TrustAnswer {
    Applied,
    AppliedReloadPending,
}

#[zbus::proxy(
    interface = "page.codeberg.wvhulle.Lazaret.ClamavAdmin1",
    default_service = "page.codeberg.wvhulle.Lazaret.ClamavAdmin",
    default_path = "/page/codeberg/wvhulle/Lazaret/ClamavAdmin1"
)]
pub trait ClamavAdmin1 {
    fn list_tunable_settings(&self) -> Result<Vec<String>, AdminRequestError>;

    #[zbus(allow_interactive_auth)]
    fn set_settings(
        &self,
        setting_values: &SettingValues,
    ) -> Result<SettingsAnswer, AdminRequestError>;

    #[zbus(allow_interactive_auth)]
    fn reset_settings(&self, setting_names: &[String])
    -> Result<SettingsAnswer, AdminRequestError>;

    #[zbus(allow_interactive_auth)]
    fn trust_file(
        &self,
        sha256_hex: &str,
        file_size: u64,
    ) -> Result<TrustAnswer, AdminRequestError>;

    #[zbus(allow_interactive_auth)]
    fn forget_trusted_file(&self, sha256_hex: &str) -> Result<TrustAnswer, AdminRequestError>;

    #[zbus(allow_interactive_auth)]
    fn stop_ignoring_signature(
        &self,
        signature_name: &str,
    ) -> Result<TrustAnswer, AdminRequestError>;
}

#[cfg(test)]
mod admin_interface_tests {
    use zbus::wire::{LE, serialized::Context, to_bytes};

    use super::*;

    fn wire_text_of<Answer: Serialize + Type>(admin_answer: &Answer) -> String {
        to_bytes(Context::new(LE, 0), admin_answer)
            .expect("encoded")
            .deserialize::<String>()
            .expect("decoded")
            .0
    }

    #[test]
    fn answers_travel_as_their_kebab_case_names() {
        assert_eq!(wire_text_of(&SettingsAnswer::Applied), "applied");
        assert_eq!(wire_text_of(&SettingsAnswer::RolledBack), "rolled-back");
        assert_eq!(wire_text_of(&TrustAnswer::Applied), "applied");
        assert_eq!(
            wire_text_of(&TrustAnswer::AppliedReloadPending),
            "applied-reload-pending"
        );
        assert_eq!(SettingsAnswer::SIGNATURE, "s");
        assert_eq!(TrustAnswer::SIGNATURE, "s");
    }

    #[test]
    fn a_trust_answer_is_never_decoded_as_a_rollback() {
        let encoded_rollback =
            to_bytes(Context::new(LE, 0), &SettingsAnswer::RolledBack).expect("encoded");
        assert!(encoded_rollback.deserialize::<TrustAnswer>().is_err());
        let decoded_answer: SettingsAnswer = encoded_rollback.deserialize().expect("decoded").0;
        assert_eq!(decoded_answer, SettingsAnswer::RolledBack);
    }
}

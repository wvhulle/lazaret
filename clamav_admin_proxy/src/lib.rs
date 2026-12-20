mod admin_call_failure;
mod admin_interface;
mod admin_request_error;
mod setting_values;

pub use admin_call_failure::AdminCallFailure;
pub use admin_interface::{ClamavAdmin1Proxy, SettingsAnswer, TrustAnswer};
pub use admin_request_error::AdminRequestError;
pub use setting_values::{SettingValues, SettingValuesRefusal};

pub const BUS_NAME: &str = "page.codeberg.wvhulle.Lazaret.ClamavAdmin";
pub const OBJECT_PATH: &str = "/page/codeberg/wvhulle/Lazaret/ClamavAdmin1";
pub const INTERFACE_NAME: &str = "page.codeberg.wvhulle.Lazaret.ClamavAdmin1";

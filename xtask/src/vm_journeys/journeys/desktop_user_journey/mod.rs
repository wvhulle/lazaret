mod documents_and_submissions;
mod on_access_alerts;
mod signature_updates;

use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::PathBuf, time::Duration};

use clap::ValueEnum;

use crate::vm_journeys::{
    harness::{journey_progress::SAMPLE_HOME, session_widgets::SessionWidgets},
    remote_nodes::fake_internet::clear_request_log,
};

const ABUSE_CH_KEY: &str = "FIXTUREKEYMUSTNEVERAPPEAR";
const VIRUSTOTAL_KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const NON_UTF8_FILE_NAME: &[u8] = b"r\xe9sum\xe9-copy.exe";
const LONG_WAIT: Duration = Duration::from_secs(120);

struct JourneyPaths {
    downloads: String,
    documents: String,
    quarantine_directory: String,
}

impl JourneyPaths {
    fn for_sample_user() -> Self {
        Self {
            downloads: format!("{SAMPLE_HOME}/Downloads"),
            documents: format!("{SAMPLE_HOME}/Documents"),
            quarantine_directory: format!("{SAMPLE_HOME}/.local/share/lazaret/quarantine"),
        }
    }

    fn download(&self, file_name: &str) -> String {
        format!("{}/{file_name}", self.downloads)
    }

    fn blocked_invoice(&self) -> String {
        self.download("invoice.pdf.exe")
    }

    fn document(&self, file_name: &str) -> String {
        format!("{}/{file_name}", self.documents)
    }

    fn non_utf8_document(&self) -> PathBuf {
        PathBuf::from(&self.documents).join(OsStr::from_bytes(NON_UTF8_FILE_NAME))
    }
}

fn contains_bytes(searched_bytes: &[u8], wanted_bytes: &[u8]) -> bool {
    searched_bytes
        .windows(wanted_bytes.len())
        .any(|byte_window| byte_window == wanted_bytes)
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum DesktopUserStep {
    ClearFakeInternetLog,
    CheckStartedWithoutWindow,
    PlaceInvoiceDownload,
    CheckInvoiceAlert,
    LookUpSignatureWhileBazaarRefuses,
    CheckSignatureLookUp,
    QuarantineFromTimeline,
    CheckTimelineQuarantine,
    OpenDetectionsFromTray,
    PlaceThrowawayDownload,
    DeleteThrowawayDownload,
    ColleaguePlacesInvoiceOnTeamShare,
    ScanAndQuarantineDocuments,
    CheckDocumentsQuarantined,
    UploadInvoiceToBazaar,
    CheckInvoiceUploadAndUploadAgain,
    IgnoreDetectionThroughResultMenu,
    StartUpdateOverDroppingNetwork,
    CheckUpdateFailed,
    StartUpdateWithWrongUrlhausDigest,
    CheckUpdateInstalledSignatures,
    PlaceDownloadWhileClosed,
    CheckMissedDetectionsSummary,
    CheckApiKeysNeverStored,
}

pub fn run_desktop_user_step(desktop_user_step: DesktopUserStep) {
    let journey_paths = JourneyPaths::for_sample_user();
    match desktop_user_step {
        DesktopUserStep::ClearFakeInternetLog => clear_request_log(),
        DesktopUserStep::CheckStartedWithoutWindow => {
            on_access_alerts::check_started_without_window();
        }
        DesktopUserStep::PlaceInvoiceDownload => {
            on_access_alerts::place_invoice_download(&journey_paths);
        }
        DesktopUserStep::CheckInvoiceAlert => on_access_alerts::check_invoice_alert(&journey_paths),
        DesktopUserStep::LookUpSignatureWhileBazaarRefuses => {
            on_access_alerts::look_up_signature_while_bazaar_refuses(&SessionWidgets::connect());
        }
        DesktopUserStep::CheckSignatureLookUp => {
            on_access_alerts::check_signature_look_up(&SessionWidgets::connect());
        }
        DesktopUserStep::QuarantineFromTimeline => {
            on_access_alerts::quarantine_from_timeline(&SessionWidgets::connect());
        }
        DesktopUserStep::CheckTimelineQuarantine => {
            on_access_alerts::check_timeline_quarantine(&SessionWidgets::connect(), &journey_paths);
        }
        DesktopUserStep::OpenDetectionsFromTray => {
            on_access_alerts::open_detections_from_tray(&SessionWidgets::connect());
        }
        DesktopUserStep::PlaceThrowawayDownload => {
            on_access_alerts::place_throwaway_download(&journey_paths);
        }
        DesktopUserStep::DeleteThrowawayDownload => {
            on_access_alerts::delete_throwaway_download(&SessionWidgets::connect(), &journey_paths);
        }
        DesktopUserStep::ColleaguePlacesInvoiceOnTeamShare => {
            on_access_alerts::colleague_places_invoice_on_team_share();
        }
        DesktopUserStep::ScanAndQuarantineDocuments => {
            documents_and_submissions::scan_and_quarantine_documents(
                &SessionWidgets::connect(),
                &journey_paths,
            );
        }
        DesktopUserStep::CheckDocumentsQuarantined => {
            documents_and_submissions::check_documents_quarantined(&SessionWidgets::connect());
        }
        DesktopUserStep::UploadInvoiceToBazaar => {
            documents_and_submissions::upload_invoice_to_bazaar(&SessionWidgets::connect());
        }
        DesktopUserStep::CheckInvoiceUploadAndUploadAgain => {
            documents_and_submissions::check_invoice_upload_and_upload_again(
                &SessionWidgets::connect(),
            );
        }
        DesktopUserStep::IgnoreDetectionThroughResultMenu => {
            documents_and_submissions::ignore_detection_through_result_menu(
                &SessionWidgets::connect(),
                &journey_paths,
            );
        }
        DesktopUserStep::StartUpdateOverDroppingNetwork => {
            signature_updates::start_update_over_dropping_network();
        }
        DesktopUserStep::CheckUpdateFailed => {
            signature_updates::check_update_failed(&SessionWidgets::connect());
        }
        DesktopUserStep::StartUpdateWithWrongUrlhausDigest => {
            signature_updates::start_update_with_wrong_urlhaus_digest();
        }
        DesktopUserStep::CheckUpdateInstalledSignatures => {
            signature_updates::check_update_installed_signatures(&SessionWidgets::connect());
        }
        DesktopUserStep::PlaceDownloadWhileClosed => {
            on_access_alerts::place_download_while_closed(&journey_paths);
        }
        DesktopUserStep::CheckMissedDetectionsSummary => {
            on_access_alerts::check_missed_detections_summary(&journey_paths);
        }
        DesktopUserStep::CheckApiKeysNeverStored => {
            signature_updates::check_api_keys_never_stored()
        }
    }
}

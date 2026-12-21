mod harness;
mod journeys;
mod remote_nodes;

use clap::Subcommand;
pub use journeys::{
    administrator_journey::AdministratorStep, desktop_user_journey::DesktopUserStep,
};
pub use remote_nodes::{
    fake_internet_server::{FakeInternetFailure, FakeInternetServerOptions, serve_fake_internet},
    team_share_server::{TeamSharePlacementOptions, serve_team_share_placement},
};

#[derive(Clone, Copy, Debug, Subcommand)]
pub enum JourneyStep {
    DesktopUser {
        #[arg(value_enum)]
        desktop_user_step: DesktopUserStep,
    },
    Administrator {
        #[arg(value_enum)]
        administrator_step: AdministratorStep,
    },
}

pub fn run_vm_journey_step(journey_step: JourneyStep) {
    harness::journey_progress::record_evidence_on_failure();
    harness::lazaret_application::assert_lazaret_never_crashed();
    match journey_step {
        JourneyStep::DesktopUser { desktop_user_step } => {
            journeys::desktop_user_journey::run_desktop_user_step(desktop_user_step);
        }
        JourneyStep::Administrator { administrator_step } => {
            journeys::administrator_journey::run_administrator_step(administrator_step);
        }
    }
    harness::lazaret_application::assert_lazaret_never_crashed();
}

pub fn describe_session_widgets() -> Vec<String> {
    harness::journey_progress::visible_widget_descriptions()
}

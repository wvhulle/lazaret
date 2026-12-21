use std::process::{Command, ExitStatus, Stdio};

pub struct CommandOutcome {
    pub exit_status: ExitStatus,
    pub combined_output: String,
}

fn command_line_text(program: &str, arguments: &[&str]) -> String {
    std::iter::once(program)
        .chain(arguments.iter().copied())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn run_command(program: &str, arguments: &[&str]) -> CommandOutcome {
    let command_output = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|start_failure| panic!("{program} could not be started: {start_failure}"));
    CommandOutcome {
        exit_status: command_output.status,
        combined_output: format!(
            "{}{}",
            String::from_utf8_lossy(&command_output.stdout),
            String::from_utf8_lossy(&command_output.stderr)
        ),
    }
}

pub fn succeed(program: &str, arguments: &[&str]) -> String {
    let command_outcome = run_command(program, arguments);
    assert!(
        command_outcome.exit_status.success(),
        "`{}` failed with {}:\n{}",
        command_line_text(program, arguments),
        command_outcome.exit_status,
        command_outcome.combined_output
    );
    command_outcome.combined_output
}

fn sudo_arguments<'argument>(arguments: &[&'argument str]) -> Vec<&'argument str> {
    std::iter::once("-n")
        .chain(arguments.iter().copied())
        .collect()
}

pub fn as_root(arguments: &[&str]) -> String {
    succeed("sudo", &sudo_arguments(arguments))
}

pub fn as_root_outcome(arguments: &[&str]) -> CommandOutcome {
    run_command("sudo", &sudo_arguments(arguments))
}

pub fn root_file_text(file_path: &str) -> String {
    as_root(&["cat", file_path])
}

pub fn root_file_text_or_empty(file_path: &str) -> String {
    let reading_outcome = as_root_outcome(&["cat", file_path]);
    if reading_outcome.exit_status.success() {
        reading_outcome.combined_output
    } else {
        String::new()
    }
}

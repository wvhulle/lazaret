use std::{fs, process::Command};

use serde_json::Value;

use crate::vm_journeys::harness::{desktop_notifications::json_text, system_commands::succeed};

pub const ARTIFACTS_DIRECTORY: &str = "/tmp/vm-journey-artifacts";
const ENTER_KEYCODE: u16 = 28;
const ESCAPE_KEYCODE: u16 = 1;
const DOWN_KEYCODE: u16 = 108;

fn tree_nodes(sway_node: &Value) -> Vec<&Value> {
    ["nodes", "floating_nodes"]
        .into_iter()
        .filter_map(|child_key| sway_node.get(child_key).and_then(Value::as_array))
        .flatten()
        .flat_map(tree_nodes)
        .chain([sway_node])
        .collect()
}

pub fn visible_window_application_identifiers() -> Vec<String> {
    let tree_text = succeed("swaymsg", &["-t", "get_tree"]);
    let sway_tree: Value = serde_json::from_str(&tree_text).unwrap_or_else(|parse_failure| {
        panic!("swaymsg returned an unreadable tree: {parse_failure}")
    });
    tree_nodes(&sway_tree)
        .into_iter()
        .filter(|sway_node| sway_node.get("visible").and_then(Value::as_bool) == Some(true))
        .filter_map(|sway_node| sway_node.get("app_id"))
        .map(json_text)
        .collect()
}

#[derive(Clone, Copy, Debug)]
pub enum KeyInput {
    Enter,
    Escape,
    Down,
}

fn pressed_and_released(keycode: u16) -> [String; 3] {
    [
        "key".to_owned(),
        format!("{keycode}:1"),
        format!("{keycode}:0"),
    ]
}

fn send_key_input(key_input: KeyInput) {
    let keycode = match key_input {
        KeyInput::Enter => ENTER_KEYCODE,
        KeyInput::Escape => ESCAPE_KEYCODE,
        KeyInput::Down => DOWN_KEYCODE,
    };
    let [key_command, pressed_key, released_key] = pressed_and_released(keycode);
    succeed("ydotool", &[&key_command, &pressed_key, &released_key]);
}

pub fn send_keys(key_inputs: &[KeyInput]) {
    key_inputs.iter().copied().for_each(send_key_input);
}

pub fn take_screenshot(screenshot_name: &str) {
    if fs::create_dir_all(ARTIFACTS_DIRECTORY).is_ok() {
        let screenshot_status = Command::new("grim")
            .arg(format!("{ARTIFACTS_DIRECTORY}/{screenshot_name}.png"))
            .status();
        if let Err(screenshot_failure) = screenshot_status {
            eprintln!("the screenshot {screenshot_name} failed: {screenshot_failure}");
        }
    }
}

use relm4::{abstractions::Toaster, gtk, gtk::prelude::*};

use crate::{translated_messages, translated_messages::MessageCatalog};

pub fn copy_command_to_clipboard(
    clipboard_owner: &impl IsA<gtk::Widget>,
    toaster: &Toaster,
    message_catalog: &MessageCatalog,
    copied_command: &str,
) {
    clipboard_owner.clipboard().set_text(copied_command);
    toaster.toast(&translated_messages::widgets::command_copied_clipboard(
        message_catalog,
    ));
}

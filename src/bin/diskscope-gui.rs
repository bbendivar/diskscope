//! Desktop program. Takes an optional folder to scan at once.
#![windows_subsystem = "windows"]

fn main() {
    let root = std::env::args_os().nth(1).map(Into::into);
    if let Err(e) = diskscope::gui::run(root) {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("DiskScope")
            .set_description(e)
            .show();
    }
}

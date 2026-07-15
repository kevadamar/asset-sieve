use crate::cli::ProgressMode;
use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};
use std::io::IsTerminal;

pub fn bar(len: u64, label: &str, mode: ProgressMode) -> ProgressBar {
    let enabled = match mode {
        ProgressMode::Always => true,
        ProgressMode::Never => false,
        ProgressMode::Auto => std::io::stderr().is_terminal(),
    };
    let bar = if enabled {
        ProgressBar::new(len)
    } else {
        ProgressBar::hidden()
    };
    if enabled {
        bar.set_draw_target(ProgressDrawTarget::stderr());
    }
    bar.set_style(ProgressStyle::with_template(
        "{spinner:.cyan} {msg} [{bar:32.cyan/blue}] {pos}/{len} • {elapsed_precise} • ETA {eta_precise}",
    ).expect("valid static progress template").progress_chars("=>-"));
    bar.set_message(label.to_owned());
    bar
}

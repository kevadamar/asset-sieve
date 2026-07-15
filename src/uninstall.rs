use crate::cli::UninstallArgs;
use anyhow::{bail, Context, Result};
use std::process::Command;

const PACKAGE_NAME: &str = env!("CARGO_PKG_NAME");
const BINARY_NAME: &str = env!("CARGO_PKG_NAME");

/// Delegates removal to Cargo, the only supported global installer for this CLI.
/// A dry-run is deliberate: an installed global binary must never disappear merely
/// because a user typed a plausible command.
pub fn run(args: &UninstallArgs) -> Result<()> {
    if args.apply && !args.yes {
        bail!("global uninstall requires both --apply and --yes; omit --apply for a dry-run");
    }

    let display = command_display(args);
    if !args.apply {
        println!("DRY-RUN  would remove Cargo-installed `{BINARY_NAME}`");
        println!("Command: {display}");
        println!("No files removed. Re-run with --apply --yes to confirm.");
        return Ok(());
    }

    let mut command = Command::new(&args.cargo);
    command
        .arg("uninstall")
        .arg("--package")
        .arg(PACKAGE_NAME)
        .arg("--bin")
        .arg(BINARY_NAME);
    if let Some(root) = &args.root {
        command.arg("--root").arg(root);
    }
    let status = command.status().with_context(|| {
        format!(
            "cannot run `{}`; install Cargo or pass --cargo with its executable path",
            args.cargo
        )
    })?;
    if !status.success() {
        bail!("Cargo uninstall failed with status {status}");
    }
    println!("Uninstalled `{BINARY_NAME}` from Cargo's binary directory.");
    Ok(())
}

fn command_display(args: &UninstallArgs) -> String {
    let mut parts = vec![
        args.cargo.clone(),
        "uninstall".into(),
        "--package".into(),
        PACKAGE_NAME.into(),
        "--bin".into(),
        BINARY_NAME.into(),
    ];
    if let Some(root) = &args.root {
        parts.push("--root".into());
        parts.push(root.display().to_string());
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn shows_the_scoped_cargo_uninstall_command() {
        let args = UninstallArgs {
            cargo: "cargo".into(),
            root: Some(PathBuf::from("/tmp/bin")),
            apply: false,
            yes: false,
        };
        assert_eq!(
            command_display(&args),
            "cargo uninstall --package asset-sieve --bin asset-sieve --root /tmp/bin"
        );
    }
}

use anyhow::Result;
use asset_sieve::{cli::Cli, deletion, output, scanner, uninstall};
use clap::Parser;

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        asset_sieve::cli::Command::Scan(args) => {
            let manifest = scanner::scan(&args)?;
            output::print_scan(&manifest, args.format, args.status)?;
            if let Some(path) = &args.markdown_report {
                output::write_markdown_report(&manifest, path)?;
            }
            if !args.no_manifest {
                scanner::write_manifest(&manifest, &args.manifest)?;
            }
        }
        asset_sieve::cli::Command::Delete(args) => deletion::run(&args)?,
        asset_sieve::cli::Command::Uninstall(args) => uninstall::run(&args)?,
    }
    Ok(())
}

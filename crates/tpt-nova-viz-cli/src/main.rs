// SPDX-License-Identifier: MIT OR Apache-2.0
//! `tpt-nova-viz`: inspect, measure, convert and render files from the command line. `mcp`
//! runs the same operations as an MCP server over stdio for AI agents.
use std::process::ExitCode;
use tpt_nova_viz_cli::app::{self, Failure, USAGE};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match app::run(&args) {
        Ok(text) => {
            if !text.is_empty() {
                println!("{text}");
            }
            ExitCode::SUCCESS
        }
        Err(Failure::Usage(msg)) => {
            eprintln!("error: {msg}\n\n{USAGE}");
            ExitCode::from(2)
        }
        Err(Failure::Run(msg)) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

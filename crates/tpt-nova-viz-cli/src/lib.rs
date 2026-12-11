// SPDX-License-Identifier: MIT OR Apache-2.0
//! The operations behind the `tpt-nova-viz` command line and its MCP server, as a library so
//! other front ends (such as `tpt-nova-viz-python`) can reuse them.
pub mod app;
pub mod commands;
pub mod job;
pub mod mcp;
pub mod notes;
pub mod view;

//! Paper Trader is a $1,000 simulated account managed by eight agent roles.
//!
//! Rust gathers the market, the news and the attention each stock is getting. Models read
//! it, keep a sector newsbook, argue each stock, and make every trading decision. Rust
//! checks stock targets and processes regular-session orders on a cash ledger.

pub mod agents;
pub mod bench;
pub mod broker;
pub mod buzz;
pub mod cadence;
pub mod calendar;
pub mod cash_mergers;
mod claims;
pub mod committee;
pub mod config;
pub mod deals;
pub mod desk;
pub mod dividends;
pub mod execution;
pub mod filings;
pub mod forward;
pub mod fundamentals;
pub mod graphics;
pub mod http;
mod issuers;
pub mod llm;
pub mod market;
pub mod metrics;
pub mod models;
pub mod news;
pub mod outcomes;
pub mod overnight;
mod paired;
pub mod parallel;
pub mod portfolio;
pub mod progress;
pub mod redecision;
pub mod remote;
pub mod replay;
pub mod risk;
pub mod sectors;
pub mod sentiment;
pub mod site;
pub mod store;
pub mod study;
pub mod trend;
pub mod tune;
pub mod verify;

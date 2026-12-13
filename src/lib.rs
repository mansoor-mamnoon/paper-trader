//! Paper Trader: a $1,000 simulated account run by a desk of local language models.
//!
//! Rust gathers the market, the news and the attention each stock is getting. Models read
//! it, keep a sector newsbook, argue each stock, and make every trading decision. Rust
//! then keeps the books: it fills orders at the next open and keeps the account invested.

pub mod agents;
pub mod bench;
pub mod broker;
pub mod buzz;
pub mod calendar;
pub mod cash_mergers;
pub mod committee;
pub mod config;
pub mod desk;
pub mod execution;
pub mod fundamentals;
pub mod graphics;
pub mod http;
pub mod llm;
pub mod market;
pub mod metrics;
pub mod models;
pub mod news;
pub mod outcomes;
pub mod overnight;
pub mod parallel;
pub mod portfolio;
pub mod progress;
pub mod redecision;
pub mod remote;
pub mod replay;
pub mod sectors;
pub mod sentiment;
pub mod site;
pub mod store;
pub mod tune;
pub mod verify;

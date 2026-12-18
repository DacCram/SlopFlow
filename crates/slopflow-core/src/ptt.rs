//! Hold-Caps-Lock push-to-talk state machine (work package P1-A).
//!
//! Planned API (frozen in AGENTS.md):
//! `PttMachine::new(PttConfig)`, `PttMachine::on_input(&mut self, PttInput) -> (HookVerdict, Vec<PttAction>)`,
//! `PttMachine::is_active(&self) -> bool`.
//! Pure: no clocks, no OS calls. The Windows hook (`slopflow-win::keyboard`) feeds it.

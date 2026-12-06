//! A firewall's policy in a model of its own, for moving it to another vendor.
//!
//! `model` reads one device's rows of a collection run into a
//! [`PolicySet`]: its rules in order, each with the row it came from, its
//! zones and their interfaces, the addresses and services it names as
//! written and as the objects resolve them, the names nothing defines, the
//! applications it matches, its action, whether it is enabled and the NAT
//! it carries; the NAT rules; and what the vendor does that no rule says
//! (ASA security levels, PAN-OS's default rules, FortiOS's policy 0).
//! `report` says, for a target vendor, every rule, NAT rule and behaviour
//! that has no form there, with its rows and the reason. `emit` writes a
//! set as ASA, FortiOS, PAN-OS or Juniper SRX configuration for a person
//! to review, under the engineer's map of zones to interfaces (or, for
//! PAN-OS and SRX, to zones), with what was not translated and
//! what the text assumes. `equiv` reads that text back as a collection
//! would read a firewall answering with it and asks both the same flows,
//! so a translation is said to be equivalent in Corelens's model, or not
//! and where, and never more than that.
//!
//! Nothing here reaches a device or changes a configuration.

pub mod emit;
pub mod equiv;
pub mod model;
pub mod report;

pub use emit::{emit, Map, Report};
pub use equiv::{compare, Equivalence, Reading};
pub use model::{read_run, Cite, PolicySet, Rule, Vendor};
pub use report::{not_mapped, NotMapped, Target};

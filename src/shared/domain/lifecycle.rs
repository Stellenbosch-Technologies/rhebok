/// Where a document sits in its lifecycle. Ordered from "no demotion" to "most
/// demoted"; only `Superseded` demotes today (decision 8 ships `Proposed` at
/// 1.0, because most notes have no `status:` at all and land there).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[repr(u8)]
pub enum Lifecycle {
    /// `accepted`, `active` — and every row of an absent status file.
    #[default]
    Current = 0,
    /// `investigating`, or a `Proposed` record with at least one inbound
    /// wikilink ("used once", decision 8).
    Investigating = 1,
    /// `proposed`, `draft`, `shaping`, anything unrecognised, and anything with
    /// no `status:` key — which is every markdown note that is not a decision record.
    Proposed = 2,
    /// `superseded`. The only value that demotes.
    Superseded = 3,
}

impl Lifecycle {
    /// Map the vault's free-text `status:` onto the ladder.
    ///
    /// `has_inbound_link` is decision 8's "used once": a `Proposed` record that
    /// another note links to is `Investigating`. An inbound wikilink is the only
    /// usage signal the store holds — "retrieved once" would need a query log
    /// this tool does not keep.
    pub fn from_status(status: Option<&str>, has_inbound_link: bool) -> Lifecycle {
        let base = match status.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("accepted") | Some("active") => Lifecycle::Current,
            Some("investigating") => Lifecycle::Investigating,
            Some("superseded") => Lifecycle::Superseded,
            _ => Lifecycle::Proposed,
        };
        match (base, has_inbound_link) {
            (Lifecycle::Proposed, true) => Lifecycle::Investigating,
            (b, _) => b,
        }
    }

    /// Read path. An unrecognised byte is `Current`: a file written by a newer
    /// binary must degrade to "no demotion", never to a demotion nobody asked
    /// for and never to a panic.
    pub fn from_byte(b: u8) -> Lifecycle {
        match b {
            1 => Lifecycle::Investigating,
            2 => Lifecycle::Proposed,
            3 => Lifecycle::Superseded,
            _ => Lifecycle::Current,
        }
    }
}

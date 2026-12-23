//! The bearer tokens one key set verified (feature `jwt`), so that a client's
//! next request with the same token costs a digest instead of a signature
//! check.
//!
//! An entry stands for one successful verification and only for what cannot
//! change afterwards: the token's bytes, the keys, and the claims. The table
//! belongs to its key set and is freed with it, so a token is never found
//! under other keys and its claims are not kept past them. `exp` and `nbf`
//! are compared with the current time on every lookup. Rejected tokens are
//! never stored, so a token is only ever refused by verifying it.
//!
//! Entries are found by the SHA-256 digest of the complete token; the token
//! itself is not kept. A digest belongs to one set of at most [`WAYS`]
//! entries of at most [`MAX_PRINCIPAL_BYTES`] each. Each set has its own
//! lock, so an insertion examines and evicts at most [`WAYS`] entries and no
//! lock is held while a token is verified or a principal is copied.
//!
//! A token is stored when it verifies again while its set still holds its
//! tag. Copying a principal in and freeing the one it evicts would otherwise
//! make tokens that never come back, such as those of a client that sends a
//! new one with each request, slower than without the table. Storing a token
//! uses up its tag, so that more tokens than fit do not evict each other on
//! every request.

use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{Map, Value};

use crate::jwt::Principal;

/// Entries per set.
const WAYS: usize = 8;

/// Tags per set.
const TAGS: usize = 16;

/// Tokens longer than this are verified every time.
const MAX_TOKEN_BYTES: usize = 4 * 1024;

/// Principals estimated larger than this are not stored. The typical access
/// token's takes 3 to 4 KiB.
const MAX_PRINCIPAL_BYTES: usize = 16 * 1024;

/// The SHA-256 digest of a complete token.
pub(crate) type TokenDigest = [u8; 32];

/// The `exp` and `nbf` values that are acceptable at one time.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clock {
    earliest_exp: u64,
    latest_nbf: u64,
}

impl Clock {
    /// `now` in Unix seconds and the tolerated clock skew. `None` when `now`
    /// is less than `leeway` after 1970: the validation library subtracts
    /// the two unchecked, so there is no answer to agree with.
    pub(crate) fn new(now: u64, leeway: u64) -> Option<Self> {
        Some(Self {
            earliest_exp: now.checked_sub(leeway)?,
            latest_nbf: now.checked_add(leeway)?,
        })
    }
}

struct Entry {
    digest: TokenDigest,
    exp: u64,
    nbf: Option<u64>,
    principal: Arc<Principal>,
}

impl Entry {
    /// Whether verifying the token now would succeed again. The comparisons
    /// are those of jsonwebtoken's validation.
    fn valid(&self, clock: Clock) -> bool {
        self.exp >= clock.earliest_exp && self.nbf.is_none_or(|nbf| nbf <= clock.latest_nbf)
    }
}

#[derive(Default)]
struct Set {
    /// In insertion order.
    entries: Vec<Entry>,
    /// Parts of the digests of tokens that verified and were not stored,
    /// latest first; 0 where there is none. Two tokens may share one: that
    /// only stores the second a use early.
    tags: [u32; TAGS],
}

impl Set {
    /// Whether the token's tag was here, using it up; if not, it is now.
    fn came_back(&mut self, tag: u32) -> bool {
        let position = self.tags.iter().position(|&known| known == tag);
        match position {
            Some(at) => {
                self.tags[at..].rotate_left(1);
                self.tags[TAGS - 1] = 0;
            }
            None => {
                self.tags.rotate_right(1);
                self.tags[0] = tag;
            }
        }
        position.is_some()
    }
}

/// See the [module documentation](self).
#[derive(Default)]
pub(crate) struct VerifiedTokens {
    /// The most entries held; 0 stores nothing.
    max_tokens: usize,
    /// Allocated when the first token verifies.
    sets: OnceLock<Box<[Mutex<Set>]>>,
}

impl VerifiedTokens {
    pub(crate) fn new(max_tokens: usize) -> Self {
        Self {
            max_tokens,
            sets: OnceLock::new(),
        }
    }

    /// The digest `token` is stored under; `None` when it is never stored.
    pub(crate) fn digest(&self, token: &str) -> Option<TokenDigest> {
        if self.max_tokens == 0 || token.len() > MAX_TOKEN_BYTES {
            return None;
        }
        let digest = ring::digest::digest(&ring::digest::SHA256, token.as_bytes());
        digest.as_ref().try_into().ok()
    }

    /// Whole sets only, so that they never hold more than `max_tokens`.
    fn allocate(&self) -> Box<[Mutex<Set>]> {
        let count = (self.max_tokens / WAYS).max(1);
        std::iter::repeat_with(Mutex::default).take(count).collect()
    }

    /// The set and the tag of a token. A tag is never 0, which stands for
    /// none.
    fn locate<'s>(sets: &'s [Mutex<Set>], digest: &TokenDigest) -> (&'s Mutex<Set>, u32) {
        let [a, b, c, d, e, f, g, h, ..] = *digest;
        let index = u32::from_be_bytes([a, b, c, d]) as usize % sets.len();
        (&sets[index], u32::from_be_bytes([e, f, g, h]).max(1))
    }

    /// The principal of a token that verified before and would verify again
    /// now. A poisoned lock finds nothing.
    pub(crate) fn get(&self, digest: &TokenDigest, clock: Clock) -> Option<Arc<Principal>> {
        let (set, _) = Self::locate(self.sets.get()?, digest);
        let set = set.lock().ok()?;
        set.entries
            .iter()
            .find(|entry| entry.digest == *digest && entry.valid(clock))
            .map(|entry| Arc::clone(&entry.principal))
    }

    /// Stores a token that just verified, unless its set does not know its
    /// tag yet, its `exp` or `nbf` cannot be checked again, or its principal
    /// is too large. It takes the place of every entry of its set that is no
    /// longer valid, and of the oldest one when the set is still full.
    pub(crate) fn insert(&self, digest: TokenDigest, principal: &Principal, clock: Clock) {
        if self.max_tokens == 0 {
            return;
        }
        let sets = self.sets.get_or_init(|| self.allocate());
        let (set, tag) = Self::locate(sets, &digest);
        if !set.lock().is_ok_and(|mut set| set.came_back(tag)) {
            return;
        }
        let claims = &principal.claims;
        let Some(exp) = claims.get("exp").and_then(numeric_date) else {
            return;
        };
        let nbf = claims.get("nbf").map(numeric_date);
        if nbf == Some(None) || principal_bytes(principal) > MAX_PRINCIPAL_BYTES {
            return;
        }
        let entry = Entry {
            digest,
            exp,
            nbf: nbf.flatten(),
            principal: Arc::new(principal.clone()),
        };
        let Ok(mut set) = set.lock() else {
            return;
        };
        let entries = &mut set.entries;
        let replaced: Vec<_> = entries
            .extract_if(.., |old| old.digest == digest || !old.valid(clock))
            .collect();
        let full = entries.len() >= self.max_tokens.min(WAYS);
        let oldest = full.then(|| entries.remove(0));
        entries.push(entry);
        // Freeing principals takes longer than everything above.
        drop(set);
        drop((replaced, oldest));
    }

    /// Entries held, and `None` while no table is allocated.
    #[cfg(test)]
    pub(crate) fn stored(&self) -> Option<usize> {
        let sets = self.sets.get()?;
        let held = |set: &Mutex<Set>| set.lock().map_or(0, |set| set.entries.len());
        Some(sets.iter().map(held).sum())
    }

    /// Poisons the lock of every allocated set.
    #[cfg(test)]
    pub(crate) fn poison(&self) {
        std::thread::scope(|scope| {
            for set in self.sets.get().into_iter().flatten() {
                let holder = scope.spawn(move || {
                    let held = set.lock();
                    assert!(held.is_err(), "panics with the lock held");
                });
                assert!(holder.join().is_err());
            }
        });
    }
}

/// A NumericDate claim in whole seconds, read as jsonwebtoken's validation
/// reads it.
fn numeric_date(claim: &Value) -> Option<u64> {
    claim.as_u64().or_else(|| {
        claim
            .as_f64()
            .filter(|seconds| (0.0..u64::MAX as f64).contains(seconds))
            .map(|seconds| seconds.round() as u64)
    })
}

/// Estimated heap size of a stored principal.
fn principal_bytes(principal: &Principal) -> usize {
    let strings = |list: &[String]| size_of_val(list) + list.iter().map(String::len).sum::<usize>();
    size_of::<Principal>()
        + principal.subject.as_ref().map_or(0, String::len)
        + principal.issuer.len()
        + strings(&principal.audiences)
        + strings(&principal.scopes)
        + map_bytes(&principal.claims)
}

/// A map is counted as B-tree nodes of 11 entries that are at least 5 full,
/// so a small object is charged for the whole node it allocates.
fn map_bytes(map: &Map<String, Value>) -> usize {
    const NODE: usize = 12 * size_of::<(String, Value)>();
    let nodes = map.len().div_ceil(5);
    let entries = map
        .iter()
        .map(|(name, value)| name.len() + value_bytes(value));
    nodes * NODE + entries.sum::<usize>()
}

fn value_bytes(value: &Value) -> usize {
    match value {
        Value::String(text) => text.len(),
        Value::Array(items) => {
            size_of_val(items.as_slice()) + items.iter().map(value_bytes).sum::<usize>()
        }
        Value::Object(map) => map_bytes(map),
        Value::Null | Value::Bool(_) | Value::Number(_) => 0,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use jsonwebtoken::{
        Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode,
        get_current_timestamp,
    };
    use serde_json::json;

    use super::*;

    /// Now, with a leeway of 30 seconds.
    fn at(now: u64) -> Clock {
        Clock::new(now, 30).unwrap()
    }

    fn principal(claims: Value) -> Principal {
        let mut principal = Principal::new("https://issuer.test");
        principal.claims = serde_json::from_value(claims).unwrap();
        principal
    }

    fn expiring(exp: u64) -> Principal {
        principal(json!({ "exp": exp }))
    }

    /// A digest of set `set`, told apart by `tag`.
    fn digest_in(set: u32, tag: u32) -> TokenDigest {
        let mut digest = [7; 32];
        digest[..4].copy_from_slice(&set.to_be_bytes());
        digest[4..8].copy_from_slice(&(tag + 1).to_be_bytes());
        digest
    }

    /// Inserts a token until it is stored, or never will be.
    fn store(tokens: &VerifiedTokens, digest: TokenDigest, principal: &Principal, clock: Clock) {
        for _ in 0..2 {
            tokens.insert(digest, principal, clock);
        }
    }

    /// Both ends of the accepted window, as jsonwebtoken draws them: `exp`
    /// may lie up to the leeway in the past, `nbf` up to it in the future.
    /// The clock may also step back.
    #[test]
    fn exp_and_nbf_are_checked_on_every_lookup() {
        let tokens = VerifiedTokens::new(1_024);
        let digest = digest_in(0, 0);
        let principal = principal(json!({ "exp": 1_100, "nbf": 900 }));
        store(&tokens, digest, &principal, at(1_000));
        for (now, found) in [(1_131, false), (1_130, true), (870, true), (869, false)] {
            let hit = tokens.get(&digest, at(now)).is_some();
            assert_eq!(hit, found, "at {now}");
        }
        assert_eq!(*tokens.get(&digest, at(1_000)).unwrap(), principal);
    }

    /// A clock that cannot be compared with `exp` judges nothing, instead of
    /// accepting every `exp`.
    #[test]
    fn a_clock_within_the_leeway_of_1970_is_unusable() {
        assert!(Clock::new(29, 30).is_none());
        assert_eq!(Clock::new(30, 30).unwrap().earliest_exp, 0);
        assert!(Clock::new(u64::MAX, 1).is_none());
    }

    #[test]
    fn the_table_is_bounded_and_evicts_the_oldest_entry_of_a_set() {
        for (max_tokens, held) in [(1, 1), (7, 7), (8, 8), (20, 16), (1_024, 1_024)] {
            let tokens = VerifiedTokens::new(max_tokens);
            for tag in 0..20 {
                for set in 0..128 {
                    let digest = digest_in(set, tag);
                    store(&tokens, digest, &expiring(2_000), at(1_000));
                }
            }
            assert_eq!(tokens.stored(), Some(held), "of {max_tokens}");
        }
        let tokens = VerifiedTokens::new(1_024);
        for tag in 0..20 {
            store(&tokens, digest_in(5, tag), &expiring(2_000), at(1_000));
        }
        for tag in 0..20 {
            let found = tokens.get(&digest_in(5, tag), at(1_000)).is_some();
            assert_eq!(found, tag >= 12, "tag {tag}");
        }
    }

    /// Entries that can never be found again go before any that can.
    #[test]
    fn invalid_entries_make_room_first() {
        let tokens = VerifiedTokens::new(1_024);
        store(&tokens, digest_in(0, 0), &expiring(2_000), at(1_000));
        store(&tokens, digest_in(0, 1), &expiring(1_010), at(1_000));
        for tag in 2..=8 {
            let digest = digest_in(0, tag);
            store(&tokens, digest, &expiring(2_000), at(1_100));
        }
        assert_eq!(tokens.stored(), Some(WAYS));
        assert!(tokens.get(&digest_in(0, 0), at(1_100)).is_some());
    }

    /// A token is stored on its second use, and once however many concurrent
    /// uses store it. One that never comes back leaves no principal behind.
    #[test]
    fn a_token_is_stored_when_it_comes_back() {
        let tokens = VerifiedTokens::new(1_024);
        let verified = |tag| {
            tokens.insert(digest_in(0, tag), &expiring(2_000), at(1_000));
            tokens.stored().unwrap()
        };
        for once in 1..=100 {
            assert_eq!(verified(once), 0);
        }
        for _ in 0..4 {
            assert_eq!(verified(100), 1);
        }
        // Too many others came in between.
        assert_eq!(verified(1), 1);
    }

    /// The places for tags start out 0, which no token's tag may match.
    #[test]
    fn a_tag_of_zero_is_not_known_from_the_start() {
        let tokens = VerifiedTokens::new(1_024);
        let mut digest = digest_in(0, 0);
        digest[4..8].fill(0);
        for stored in [0, 1] {
            tokens.insert(digest, &expiring(2_000), at(1_000));
            assert_eq!(tokens.stored(), Some(stored));
        }
    }

    /// Storing a token uses up its tag, so once evicted it has to come back
    /// twice, like any other.
    #[test]
    fn an_evicted_token_is_not_stored_at_once() {
        let tokens = VerifiedTokens::new(1);
        let found = |tag| tokens.get(&digest_in(0, tag), at(1_000)).is_some();
        store(&tokens, digest_in(0, 0), &expiring(2_000), at(1_000));
        store(&tokens, digest_in(0, 1), &expiring(2_000), at(1_000));
        assert!(found(1) && !found(0));
        tokens.insert(digest_in(0, 0), &expiring(2_000), at(1_000));
        assert!(found(1) && !found(0));
        tokens.insert(digest_in(0, 0), &expiring(2_000), at(1_000));
        assert!(found(0) && !found(1));
    }

    #[test]
    fn tokens_that_cannot_be_checked_again_or_are_too_large_are_not_stored() {
        let tokens = VerifiedTokens::new(1_024);
        // 3 KB of JSON, but every object allocates a whole map node.
        let small_objects = vec![json!({ "": 0 }); 400];
        for claims in [
            json!({}),
            json!({ "exp": "2000" }),
            json!({ "exp": -1 }),
            json!({ "exp": 1e300 }),
            json!({ "exp": 2_000, "nbf": null }),
            json!({ "exp": 2_000, "name": "x".repeat(MAX_PRINCIPAL_BYTES) }),
            json!({ "exp": 2_000, "nested": small_objects }),
        ] {
            store(&tokens, digest_in(0, 0), &principal(claims), at(1_000));
            assert_eq!(tokens.stored(), Some(0));
        }
        assert!(tokens.digest(&"x".repeat(MAX_TOKEN_BYTES)).is_some());
        assert!(tokens.digest(&"x".repeat(MAX_TOKEN_BYTES + 1)).is_none());
    }

    #[test]
    fn a_size_of_zero_stores_nothing() {
        let tokens = VerifiedTokens::new(0);
        assert!(tokens.digest("abc").is_none());
        store(&tokens, digest_in(0, 0), &expiring(2_000), at(1_000));
        assert_eq!(tokens.stored(), None);
        assert!(tokens.get(&digest_in(0, 0), at(1_000)).is_none());
    }

    /// The dates a stored token is found under are those jsonwebtoken
    /// accepts, at both ends of the window and in quarters of a second.
    #[test]
    fn a_token_is_found_exactly_when_jsonwebtoken_accepts_its_dates() {
        const LEEWAY: u64 = 30;
        let secret = [7; 32];
        let mut validation = Validation::new(Algorithm::HS256);
        validation.set_required_spec_claims(&["exp"]);
        validation.validate_aud = false;
        validation.validate_nbf = true;
        validation.leeway = LEEWAY;
        let signing = EncodingKey::from_secret(&secret).unwrap();
        let verifying = DecodingKey::from_secret(&secret).unwrap();
        let accepted = |claims: &Value| {
            let token = encode(&Header::default(), claims, &signing).unwrap();
            decode::<Value>(&token, &verifying, &validation).is_ok()
        };
        let found = |claims: &Value, clock| {
            let tokens = VerifiedTokens::new(1);
            store(&tokens, digest_in(0, 0), &principal(claims.clone()), clock);
            tokens.get(&digest_in(0, 0), clock).is_some()
        };
        for quarter in -8..=8_i32 {
            let near = |second: u64| match quarter % 4 {
                0 => json!(second.saturating_add_signed(i64::from(quarter / 4))),
                _ => json!(second as f64 + f64::from(quarter) / 4.0),
            };
            // jsonwebtoken reads the clock itself: again if it moved on.
            let (library, ours) = loop {
                let now = get_current_timestamp();
                let clock = Clock::new(now, LEEWAY).unwrap();
                let claims = [
                    json!({ "exp": near(now - LEEWAY) }),
                    json!({ "exp": now + 1_000, "nbf": near(now + LEEWAY) }),
                ];
                let library = claims.each_ref().map(accepted);
                if get_current_timestamp() == now {
                    break (library, claims.each_ref().map(|c| found(c, clock)));
                }
            };
            assert_eq!(library, [quarter >= -2, quarter < 2], "{quarter}/4");
            assert_eq!(ours, library, "{quarter}/4");
        }
    }

    #[test]
    fn fractional_dates_round_as_jsonwebtoken_rounds_them() {
        assert_eq!(numeric_date(&json!(1_000.4)), Some(1_000));
        assert_eq!(numeric_date(&json!(1_000.5)), Some(1_001));
        assert_eq!(numeric_date(&json!(u64::MAX)), Some(u64::MAX));
    }

    /// The digest covers every byte of the token.
    #[test]
    fn the_digest_is_sha256() {
        let digest = VerifiedTokens::new(1).digest("abc").unwrap();
        let hex: String = digest.map(|b| format!("{b:02x}")).concat();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}

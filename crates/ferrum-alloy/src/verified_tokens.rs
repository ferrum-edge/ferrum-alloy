//! The bearer tokens a [`JwtVerifier`](crate::jwt::JwtVerifier) accepted
//! recently (feature `jwt`), so that a client's next request with the same
//! token costs a digest instead of a signature check.
//!
//! An entry stands for one successful verification and only for what cannot
//! change afterwards: the token's bytes, the key set that verified it, and
//! the claims. Everything that can change is checked on every lookup: the
//! caller passes the key set it would verify with now, and `exp` and `nbf`
//! are compared with the current time. Rejected tokens are never stored, so
//! a token is only ever refused by verifying it.
//!
//! Entries are found by the SHA-256 digest of the complete token; the token
//! itself is not kept. The table holds at most [`SETS`] × [`WAYS`] entries of
//! at most [`MAX_PRINCIPAL_BYTES`] each. A digest belongs to one set, which
//! has its own lock, so an insertion examines and evicts at most [`WAYS`]
//! entries and no lock is held while a token is verified.
//!
//! A token is stored the second time it verifies. Copying a principal in and
//! freeing the one it evicts would otherwise make tokens that never come
//! back, such as those of a client that sends a new one with each request,
//! slower than without the table.

use std::sync::{Arc, Mutex, Weak};

use serde_json::{Map, Value};

use crate::jwt::Principal;

/// Independently locked sets.
const SETS: usize = 128;

/// Entries per set.
const WAYS: usize = 8;

/// Tokens per set that are known to have verified once.
const CANDIDATES: usize = 16;

/// Tokens longer than this are verified every time.
const MAX_TOKEN_BYTES: usize = 4 * 1024;

/// Principals estimated larger than this are not stored. The typical access
/// token's takes 3 to 4 KiB.
const MAX_PRINCIPAL_BYTES: usize = 16 * 1024;

/// The SHA-256 digest of a complete token.
pub(crate) type TokenDigest = [u8; 32];

/// The digest `token` is stored under; `None` when it is never stored.
pub(crate) fn digest(token: &str) -> Option<TokenDigest> {
    if token.len() > MAX_TOKEN_BYTES {
        return None;
    }
    let digest = ring::digest::digest(&ring::digest::SHA256, token.as_bytes());
    digest.as_ref().try_into().ok()
}

/// When a decision is made: Unix seconds, and the tolerated clock skew.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clock {
    pub(crate) now: u64,
    pub(crate) leeway: u64,
}

struct Entry<K> {
    digest: TokenDigest,
    /// The key set that verified the token. `Weak`, so that an entry neither
    /// keeps retired keys alive nor mistakes a later key set for this one:
    /// the address is not reused while the entry exists.
    keys: Weak<K>,
    exp: u64,
    nbf: Option<u64>,
    principal: Arc<Principal>,
}

impl<K> Entry<K> {
    /// Whether verifying the token with `keys` now would succeed again. The
    /// comparisons are those of jsonwebtoken's validation.
    fn valid(&self, keys: &Arc<K>, clock: Clock) -> bool {
        std::ptr::eq(self.keys.as_ptr(), Arc::as_ptr(keys))
            && self.exp >= clock.now.saturating_sub(clock.leeway)
            && self
                .nbf
                .is_none_or(|nbf| nbf <= clock.now.saturating_add(clock.leeway))
    }
}

struct Set<K> {
    /// In insertion order.
    entries: Vec<Entry<K>>,
    /// Parts of the digests of tokens that verified once, latest first. Two
    /// tokens may share one: that only stores the second a use early.
    candidates: [u32; CANDIDATES],
}

/// See the [module documentation](self). `K` is the key set.
pub(crate) struct VerifiedTokens<K> {
    sets: Box<[Mutex<Set<K>>]>,
}

impl<K> VerifiedTokens<K> {
    pub(crate) fn new() -> Self {
        let empty = || {
            Mutex::new(Set {
                entries: Vec::new(),
                candidates: [0; CANDIDATES],
            })
        };
        Self {
            sets: std::iter::repeat_with(empty).take(SETS).collect(),
        }
    }

    fn set(&self, digest: &TokenDigest) -> &Mutex<Set<K>> {
        &self.sets[usize::from(digest[0]) % SETS]
    }

    /// Whether the token verified before, as far as its set remembers; if
    /// not, it is remembered from now on.
    fn came_back(&self, digest: &TokenDigest) -> bool {
        let [_, a, b, c, d, ..] = *digest;
        let candidate = u32::from_be_bytes([a, b, c, d]);
        let Ok(mut set) = self.set(digest).lock() else {
            return false;
        };
        let known = set.candidates.contains(&candidate);
        if !known {
            set.candidates.rotate_right(1);
            set.candidates[0] = candidate;
        }
        known
    }

    /// The principal of a token that `keys` verified before and would verify
    /// again now. A poisoned lock finds nothing.
    pub(crate) fn get(
        &self,
        digest: &TokenDigest,
        keys: &Arc<K>,
        clock: Clock,
    ) -> Option<Arc<Principal>> {
        let set = self.set(digest).lock().ok()?;
        set.entries
            .iter()
            .find(|entry| entry.digest == *digest && entry.valid(keys, clock))
            .map(|entry| Arc::clone(&entry.principal))
    }

    /// Stores a token that `keys` just verified, unless it is the token's
    /// first time, its `exp` or `nbf` cannot be checked again, or its
    /// principal is too large. It takes the place of every entry of its set
    /// that is no longer valid, and of the oldest one when the set is still
    /// full.
    pub(crate) fn insert(
        &self,
        digest: TokenDigest,
        keys: &Arc<K>,
        principal: &Principal,
        clock: Clock,
    ) {
        if !self.came_back(&digest) {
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
            keys: Arc::downgrade(keys),
            exp,
            nbf: nbf.flatten(),
            principal: Arc::new(principal.clone()),
        };
        let Ok(mut set) = self.set(&digest).lock() else {
            return;
        };
        let entries = &mut set.entries;
        let replaced: Vec<_> = entries
            .extract_if(.., |old| old.digest == digest || !old.valid(keys, clock))
            .collect();
        let oldest = (entries.len() >= WAYS).then(|| entries.remove(0));
        entries.push(entry);
        // Freeing principals takes longer than everything above.
        drop(set);
        drop((replaced, oldest));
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
    use serde_json::json;

    use super::*;

    const CLOCK: Clock = Clock {
        now: 1_000,
        leeway: 30,
    };

    fn at(now: u64) -> Clock {
        Clock { now, ..CLOCK }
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
    fn digest_in(set: u8, tag: u32) -> TokenDigest {
        let mut digest = [set; 32];
        digest[1..5].copy_from_slice(&tag.to_be_bytes());
        digest
    }

    fn stored<K>(tokens: &VerifiedTokens<K>) -> usize {
        let sets = tokens.sets.iter();
        sets.map(|set| set.lock().unwrap().entries.len()).sum()
    }

    /// Inserts a token that verified before.
    fn store<K>(
        tokens: &VerifiedTokens<K>,
        digest: TokenDigest,
        keys: &Arc<K>,
        principal: &Principal,
        clock: Clock,
    ) {
        tokens.came_back(&digest);
        tokens.insert(digest, keys, principal, clock);
    }

    /// Both ends of the accepted window, as jsonwebtoken draws them: `exp`
    /// may lie up to the leeway in the past, `nbf` up to it in the future.
    #[test]
    fn exp_and_nbf_are_checked_on_every_lookup() {
        let (tokens, keys) = (VerifiedTokens::new(), Arc::new(()));
        let digest = digest_in(0, 0);
        let principal = principal(json!({ "exp": 1_100, "nbf": 900 }));
        store(&tokens, digest, &keys, &principal, CLOCK);
        for (now, found) in [(869, false), (870, true), (1_130, true), (1_131, false)] {
            let hit = tokens.get(&digest, &keys, at(now)).is_some();
            assert_eq!(hit, found, "at {now}");
        }
        assert_eq!(*tokens.get(&digest, &keys, CLOCK).unwrap(), principal);
    }

    /// An equal key set is still another one, and no later key set can take
    /// over the address of the one that verified the token.
    #[test]
    fn only_the_key_set_that_verified_a_token_finds_it() {
        let (tokens, keys) = (VerifiedTokens::new(), Arc::new(7));
        let digest = digest_in(0, 0);
        store(&tokens, digest, &keys, &expiring(2_000), CLOCK);
        assert!(tokens.get(&digest, &keys, CLOCK).is_some());
        assert!(tokens.get(&digest, &Arc::new(7), CLOCK).is_none());
        drop(keys);
        let later: Vec<_> = (0..1_000).map(|_| Arc::new(7)).collect();
        let found = |keys| tokens.get(&digest, keys, CLOCK).is_some();
        assert!(!later.iter().any(found));
    }

    #[test]
    fn the_table_is_bounded_and_evicts_the_oldest_entry_of_a_set() {
        let (tokens, keys) = (VerifiedTokens::new(), Arc::new(()));
        for tag in 0..20 {
            for set in 0..=u8::MAX {
                let digest = digest_in(set, tag);
                store(&tokens, digest, &keys, &expiring(2_000), CLOCK);
            }
        }
        assert_eq!(stored(&tokens), SETS * WAYS);
        // Digests 0 and 128 share a set, which keeps the last four tags.
        for tag in 0..20 {
            let found = tokens.get(&digest_in(0, tag), &keys, CLOCK).is_some();
            assert_eq!(found, tag >= 16, "tag {tag}");
        }
    }

    /// Entries that can never be found again go before any that can.
    #[test]
    fn invalid_entries_make_room_first() {
        let (tokens, keys) = (VerifiedTokens::new(), Arc::new(()));
        store(&tokens, digest_in(0, 0), &keys, &expiring(2_000), CLOCK);
        store(&tokens, digest_in(0, 1), &keys, &expiring(1_010), CLOCK);
        for tag in 2..=8 {
            let digest = digest_in(0, tag);
            store(&tokens, digest, &keys, &expiring(2_000), at(1_100));
        }
        assert_eq!(stored(&tokens), WAYS);
        assert!(tokens.get(&digest_in(0, 0), &keys, at(1_100)).is_some());
        // A new key set invalidates them all.
        let rotated = Arc::new(());
        store(&tokens, digest_in(0, 9), &rotated, &expiring(2_000), CLOCK);
        assert_eq!(stored(&tokens), 1);
    }

    /// A token is stored on its second use, and once however many concurrent
    /// uses store it. One that never comes back leaves no principal behind.
    #[test]
    fn a_token_is_stored_when_it_comes_back() {
        let (tokens, keys) = (VerifiedTokens::new(), Arc::new(()));
        let verified = |tag| {
            tokens.insert(digest_in(0, tag), &keys, &expiring(2_000), CLOCK);
            stored(&tokens)
        };
        for once in 1..=100 {
            assert_eq!(verified(once), 0);
        }
        for expected in [1, 1, 1] {
            assert_eq!(verified(100), expected);
        }
        // Too many others came in between.
        assert_eq!(verified(1), 1);
    }

    #[test]
    fn tokens_that_cannot_be_checked_again_or_are_too_large_are_not_stored() {
        let (tokens, keys) = (VerifiedTokens::new(), Arc::new(()));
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
            store(&tokens, digest_in(0, 0), &keys, &principal(claims), CLOCK);
            assert_eq!(stored(&tokens), 0);
        }
        assert!(digest(&"x".repeat(MAX_TOKEN_BYTES)).is_some());
        assert!(digest(&"x".repeat(MAX_TOKEN_BYTES + 1)).is_none());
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
        let hex: String = digest("abc").unwrap().map(|b| format!("{b:02x}")).concat();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}

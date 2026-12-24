//! Protected C07 pending bytes and local confirmation. No authority discovery or replay.
use super::{current, Batch, Error};
use zeroize::Zeroizing;

// Closed binary format. Never interpret a v1 personal checkpoint as this record.
const TAG: &[u8] = b"swarm-personal-pending-v2\0";

/// Borrow the original signed frames and approval from protected storage.
/// The terminal head is a prediction, never an acknowledgement or effect permit.
pub(in super::super) struct Restored<'a> {
    pub(in super::super) frames: [&'a [u8]; 2],
    pub(in super::super) approval: &'a [u8],
    pub(super) terminal: current::Head,
}

/// Consume a single big-endian length and its bytes without allocating from
/// the supplied count. Reject incomplete fields and non-native lengths.
fn take<'a>(input: &mut &'a [u8]) -> Result<&'a [u8], Error> {
    let (size, rest) = (*input).split_at_checked(8).ok_or(Error::Context)?;
    let len = u64::from_be_bytes(size.try_into().map_err(|_| Error::Context)?);
    let len = usize::try_from(len).map_err(|_| Error::Context)?;
    let (field, tail) = rest.split_at_checked(len).ok_or(Error::Context)?;
    *input = tail;
    Ok(field)
}

impl Batch<'_> {
    /// Verify the protected originals before opening the caller's protected WAL.
    /// The issuer, batch pins and path must be admitted independently. Return
    /// only the locally observed H2. A missing, canceled or inconsistent read
    /// preserves its cause and never permits a new write or replaces a witness.
    pub(in super::super) fn confirm_intent(
        &self,
        ctx: &super::state::Context,
        path: &std::path::Path,
        input: &[u8],
        issuer: &current::Authority,
    ) -> Result<current::Head, Error> {
        let saved = self.restore_intent(input, issuer)?;
        let observed = super::state::confirm_current_pair(
            ctx, path, self.authority, self.project, self.base, saved.frames,
        ).map_err(Error::Journal)?;
        if observed != saved.terminal {
            return Err(Error::Context);
        }
        Ok(observed)
    }

    /// Verify the ordered pair and detached approval before encoding. The
    /// caller must atomically publish and sync the private intent before use.
    /// No new credential, signature, checkpoint or grant is generated here.
    pub(super) fn encode_intent(
        &self,
        frames: [&[u8]; 2],
        issuer: &current::Authority,
        approval: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, Error> {
        self.verify_pair(frames[0], frames[1], issuer, approval)?;
        let fields = [frames[0], frames[1], approval];
        let size = fields.iter().try_fold(TAG.len(), |n, bytes| {
            n.checked_add(8)?.checked_add(bytes.len())
        }).ok_or(Error::Context)?;
        let mut out = Zeroizing::new(Vec::with_capacity(size));
        out.extend_from_slice(TAG);
        for field in fields {
            let len = u64::try_from(field.len()).map_err(|_| Error::Context)?;
            out.extend_from_slice(&len.to_be_bytes());
            out.extend_from_slice(field);
        }
        Ok(out)
    }

    /// Recheck a closed record against separately pinned context and issuer.
    /// Reject mismatched format, trailing bytes, signatures or chain. The caller
    /// must confirm the exact pair at H2 independently. Never append on error.
    pub(in super::super) fn restore_intent<'a>(
        &self,
        input: &'a [u8],
        issuer: &current::Authority,
    ) -> Result<Restored<'a>, Error> {
        let mut rest = input.strip_prefix(TAG).ok_or(Error::Context)?;
        let frames = [take(&mut rest)?, take(&mut rest)?];
        let approval = take(&mut rest)?;
        if !rest.is_empty() {
            return Err(Error::Context);
        }
        let terminal = self.verify_pair(frames[0], frames[1], issuer, approval)?;
        Ok(Restored { frames, approval, terminal })
    }
}

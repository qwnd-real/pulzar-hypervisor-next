<<<OLD
/// One processor's exit counts since the last summary.
///
/// Keyed on the raw exit code rather than the decoded [`Reason`], because a
/// decoded reason carries the register or vector it concerns and so is not a
/// fixed set. The codes the architecture packs into its low range get a slot
/// each; the sparse ones above it share [`Census::SPARSE`] slots, which is
/// enough for every code a working guest produces and degrades by undercounting
/// rather than by growing.
#[derive(Debug)]
pub(crate) struct Census {
    /// Counts for the codes below [`Census::DENSE`], indexed by the code.
    dense: [u32; Self::DENSE],
    /// Counts for the codes at or above it, paired with the code they are for.
    sparse: [(ExitCode, u32); Self::SPARSE],
    /// How many of [`Census::sparse`] are in use.
    sparse_used: usize,
===
/// One processor's exit counts since the last summary, and its counts by code
/// since it entered its guest.
///
/// The second set is what a reader asking after the fact is owed, and costs an
/// addition beside the first on every exit.
#[derive(Debug)]
pub(crate) struct Census {
    /// Exits by code since the last summary.
    codes: Codes,
    /// Exits by code since this processor entered its guest.
    lifetime_codes: Codes,
>>>
<<<OLD
impl Census {
    /// Exit codes below this get a counter of their own.
    const DENSE: usize = 0x100;

    /// How many distinct codes at or above [`Census::DENSE`] are counted. The
    /// architecture defines four, and a guest reaching more than this many
    /// would be reporting codes no processor documents.
    const SPARSE: usize = 8;

    /// Exits between summaries.
===
/// Exit counts keyed on the raw exit code.
///
/// Keyed on the raw exit code rather than the decoded [`Reason`], because a
/// decoded reason carries the register or vector it concerns and so is not a
/// fixed set. The codes the architecture packs into its low range get a slot
/// each; the sparse ones above it share [`SPARSE`] slots, which is enough for
/// every code a working guest produces and degrades by undercounting rather
/// than by growing.
#[derive(Debug)]
pub(crate) struct Codes {
    /// Counts for the codes below [`DENSE`], indexed by the code.
    dense: [u64; DENSE],
    /// Counts for the codes at or above it, paired with the code they are for.
    sparse: [(ExitCode, u64); SPARSE],
    /// How many of [`Codes::sparse`] are in use.
    sparse_used: usize,
}

/// Exit codes below this get a counter of their own.
pub(crate) const DENSE: usize = 0x100;

/// How many distinct codes at or above [`DENSE`] are counted. The architecture
/// defines four, and a guest reaching more than this many would be reporting
/// codes no processor documents.
pub(crate) const SPARSE: usize = 8;

impl Codes {
    /// Nothing counted.
    const fn new() -> Self {
        Self {
            dense: [0; DENSE],
            sparse: [(ExitCode::INVALID, 0); SPARSE],
            sparse_used: 0,
        }
    }

    /// The counts for the codes below [`DENSE`], indexed by the code.
    pub(crate) const fn dense(&self) -> &[u64; DENSE] {
        &self.dense
    }

    /// The counts for the codes above them, each with its code.
    pub(crate) fn sparse(&self) -> &[(ExitCode, u64)] {
        &self.sparse[..self.sparse_used]
    }

    /// Counts one exit reporting `code`.
    ///
    /// Saturating because a counter that wrapped would report a stuck guest as
    /// an idle one, which is the opposite of what this is for.
    fn count(&mut self, code: ExitCode) {
        if let Ok(index) = usize::try_from(code.bits())
            && index < DENSE
        {
            self.dense[index] = self.dense[index].saturating_add(1);
        } else {
            self.count_sparse(code);
        }
    }

    /// Counts one exit whose code is outside the dense range, ignoring it if
    /// this is already tracking [`SPARSE`] distinct such codes.
    fn count_sparse(&mut self, code: ExitCode) {
        for entry in &mut self.sparse[..self.sparse_used] {
            if entry.0 == code {
                entry.1 = entry.1.saturating_add(1);
                return;
            }
        }
        if self.sparse_used < SPARSE {
            self.sparse[self.sparse_used] = (code, 1);
            self.sparse_used += 1;
        }
    }

    /// The most frequent code still counted, or `None` once none is left.
    fn hottest(&self) -> Option<(ExitCode, u64)> {
        let dense = self
            .dense
            .iter()
            .enumerate()
            .filter(|(_, count)| **count > 0)
            .map(|(index, count)| (ExitCode::from_bits(index as u64), *count));
        let sparse = self
            .sparse()
            .iter()
            .filter(|(_, count)| *count > 0)
            .copied();
        dense.chain(sparse).max_by_key(|(_, count)| *count)
    }

    /// Forgets `code`, so the next [`Codes::hottest`] names the one below it.
    fn clear(&mut self, code: ExitCode) {
        if let Ok(index) = usize::try_from(code.bits())
            && index < DENSE
        {
            self.dense[index] = 0;
            return;
        }
        for entry in &mut self.sparse[..self.sparse_used] {
            if entry.0 == code {
                entry.1 = 0;
                return;
            }
        }
    }
}

impl Census {
    /// Exits between summaries.
>>>
<<<OLD
        Self {
            dense: [0; Self::DENSE],
            sparse: [(ExitCode::INVALID, 0); Self::SPARSE],
            sparse_used: 0,
            incomplete_ipi
===
        Self {
            codes: Codes::new(),
            lifetime_codes: Codes::new(),
            incomplete_ipi
>>>
<<<OLD
    pub(crate) fn record(&mut self, vcpu: &Vcpu) {
        let code = vcpu.primary_control().exit_code;
        let raw = code.bits();
        // Saturating because a counter that wrapped would report a stuck guest
        // as an idle one, which is the opposite of what this is for.
        if let Ok(index) = usize::try_from(raw)
            && index < Self::DENSE
        {
            self.dense[index] = self.dense[index].saturating_add(1);
        } else {
            self.count_sparse(code);
        }
        self.counted
===
    pub(crate) fn record(&mut self, vcpu: &Vcpu) {
        let code = vcpu.primary_control().exit_code;
        self.codes.count(code);
        self.lifetime_codes.count(code);
        self.counted
>>>
<<<OLD
    /// Counts one exit whose code is outside the dense range, ignoring it if
    /// this census is already tracking [`Census::SPARSE`] distinct such codes.
    fn count_sparse(&mut self, code: ExitCode) {
        for entry in &mut self.sparse[..self.sparse_used] {
            if entry.0 == code {
                entry.1 = entry.1.saturating_add(1);
                return;
            }
        }
        if self.sparse_used < Self::SPARSE {
            self.sparse[self.sparse_used] = (code, 1);
            self.sparse_used += 1;
        }
    }

===
    /// Exits counted since this processor entered its guest.
    pub(crate) const fn lifetime(&self) -> u64 {
        self.lifetime
    }

    /// Those exits by code.
    pub(crate) const fn lifetime_codes(&self) -> &Codes {
        &self.lifetime_codes
    }

>>>
<<<OLD
        for _ in 0..Self::NAMED {
            let Some((code, count)) = self.hottest() else {
                break;
            };
            match code.reason() {
                Some(reason) => info!("exits:   {count} of {reason:?}"),
                None => info!("exits:   {count} of undocumented code {:#x}", code.bits()),
            }
            self.clear(code);
        }
===
        for _ in 0..Self::NAMED {
            let Some((code, count)) = self.codes.hottest() else {
                break;
            };
            match code.reason() {
                Some(reason) => info!("exits:   {count} of {reason:?}"),
                None => info!("exits:   {count} of undocumented code {:#x}", code.bits()),
            }
            self.codes.clear(code);
        }
>>>
<<<OLD
        self.dense.fill(0);
        self.sparse_used = 0;
        self.incomplete_ipi.fill(0);
===
        self.codes = Codes::new();
        self.incomplete_ipi.fill(0);
>>>
<<<OLD
    /// The most frequent code still counted, or `None` once none is left.
    fn hottest(&self) -> Option<(ExitCode, u32)> {
        let dense = self
            .dense
            .iter()
            .enumerate()
            .filter(|(_, count)| **count > 0)
            .map(|(index, count)| (ExitCode::from_bits(index as u64), *count));
        let sparse = self.sparse[..self.sparse_used]
            .iter()
            .filter(|(_, count)| *count > 0)
            .copied();
        dense.chain(sparse).max_by_key(|(_, count)| *count)
    }

    /// Forgets `code`, so the next [`Census::hottest`] names the one below it.
    fn clear(&mut self, code: ExitCode) {
        if let Ok(index) = usize::try_from(code.bits())
            && index < Self::DENSE
        {
            self.dense[index] = 0;
            return;
        }
        for entry in &mut self.sparse[..self.sparse_used] {
            if entry.0 == code {
                entry.1 = 0;
                return;
            }
        }
    }
}
===
}
>>>

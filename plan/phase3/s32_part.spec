    /// Makes immutable hypervisor-owned entry code or data visible to the
    /// guest, and answers with what that made stricter.
@@@@
    /// Stops watching the writes of one page of the guest's memory, after
    /// which they reach the page without an exit.
    ///
    /// Grants permission, so the [`Change`] it answers with owes nothing; it
    /// is answered all the same, for a caller to discharge as it does every
    /// other.
    ///
    /// # Errors
    ///
    /// [`PartitionError::Npt`] if the page is not a page boundary or the
    /// tables describing it cannot be reached.
    pub fn untrack(&self, page: PhysAddr) -> Result<Change, PartitionError> {
        Ok(self.npt.untrack(page)?)
    }

    /// Makes immutable hypervisor-owned entry code or data visible to the
    /// guest, and answers with what that made stricter.

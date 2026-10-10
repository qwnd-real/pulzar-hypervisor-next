pairs = [
('''    /// Acts on one of the portal's notifications.''','''    /// Whether firmware has handed the machine over: `ExitBootServices`
    /// succeeded, whether or not the guest has left the portal yet.
    pub(crate) const fn handed(&self) -> bool {
        matches!(self.stage, Stage::Handed | Stage::Gone)
    }

    /// Acts on one of the portal's notifications.'''),
]

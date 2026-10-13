//! Usages: what a control or a collection is for.
//!
//! A usage is a page and an ID on it (HID 1.11 §5.5, §6.2.2.8); the HID Usage
//! Tables assign both. Only the usages a mouse is made of are named here, with
//! the IDs of HUT 1.7: the layer recognises mice and nothing else, and every
//! other usage is just a number that compares unequal to these.

/// A usage page: the high half of a usage (HUT 1.7 §3, Table 3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UsagePage(u16);

impl UsagePage {
    /// Generic Desktop, the page of pointers, mice and their axes (0x01).
    pub const GENERIC_DESKTOP: Self = Self(0x01);
    /// Button, whose usage ID is the button's number (0x09).
    pub const BUTTON: Self = Self(0x09);
    /// Consumer, the page of the horizontal wheel (0x0C).
    pub const CONSUMER: Self = Self(0x0C);
    /// The first of the pages a vendor defines (0xFF00 to 0xFFFF).
    const FIRST_VENDOR_DEFINED: u16 = 0xFF00;

    /// The page with this number.
    #[must_use]
    pub const fn new(page: u16) -> Self {
        Self(page)
    }

    /// The page's number.
    #[must_use]
    pub const fn code(self) -> u16 {
        self.0
    }

    /// Whether the page is one a vendor defines, whose usages a parser
    /// cannot know the meaning of.
    #[must_use]
    pub const fn is_vendor_defined(self) -> bool {
        self.0 >= Self::FIRST_VENDOR_DEFINED
    }
}

/// A usage: a page and an ID on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Usage {
    /// The page.
    pub page: UsagePage,
    /// The ID on the page.
    pub id: u16,
}

impl Usage {
    /// Generic Desktop: Pointer, a collection of axes (HUT 1.7 §4.1, 0x01).
    pub const POINTER: Self = Self::new(UsagePage::GENERIC_DESKTOP, 0x01);
    /// Generic Desktop: Mouse, an application collection (HUT 1.7
    /// §4.1, 0x02).
    pub const MOUSE: Self = Self::new(UsagePage::GENERIC_DESKTOP, 0x02);
    /// Generic Desktop: X, the horizontal axis (HUT 1.7 §4.2, 0x30).
    pub const X: Self = Self::new(UsagePage::GENERIC_DESKTOP, 0x30);
    /// Generic Desktop: Y, the vertical axis (HUT 1.7 §4.2, 0x31).
    pub const Y: Self = Self::new(UsagePage::GENERIC_DESKTOP, 0x31);
    /// Generic Desktop: Z, the axis out of the plane (HUT 1.7 §4.2, 0x32).
    pub const Z: Self = Self::new(UsagePage::GENERIC_DESKTOP, 0x32);
    /// Generic Desktop: Wheel, the vertical scroll wheel (HUT 1.7 §4.3,
    /// 0x38).
    pub const WHEEL: Self = Self::new(UsagePage::GENERIC_DESKTOP, 0x38);
    /// Generic Desktop: Resolution Multiplier, the feature that scales the
    /// controls of its collection (HUT 1.7 §4.3.1, 0x48).
    pub const RESOLUTION_MULTIPLIER: Self = Self::new(UsagePage::GENERIC_DESKTOP, 0x48);
    /// Consumer: AC Pan, the horizontal scroll wheel (HUT 1.7 §15, 0x238).
    pub const AC_PAN: Self = Self::new(UsagePage::CONSUMER, 0x238);

    /// The usage `id` on `page`.
    #[must_use]
    pub const fn new(page: UsagePage, id: u16) -> Self {
        Self { page, id }
    }

    /// The usage a four-byte `Usage` item names: the page in its high half
    /// and the ID in its low half (HID 1.11 §6.2.2.8).
    #[must_use]
    pub const fn from_extended(usage: u32) -> Self {
        let [id_low, id_high, page_low, page_high] = usage.to_le_bytes();
        Self::new(
            UsagePage::new(u16::from_le_bytes([page_low, page_high])),
            u16::from_le_bytes([id_low, id_high]),
        )
    }

    /// The button with this number; Button 0 means no button is pressed
    /// (HUT 1.7 §12).
    #[must_use]
    pub const fn button(number: u16) -> Self {
        Self::new(UsagePage::BUTTON, number)
    }
}

#[cfg(test)]
mod tests {
    use super::{Usage, UsagePage};

    #[test]
    fn an_extended_usage_carries_its_page_in_the_high_half() {
        assert_eq!(Usage::from_extended(0x000C_0238), Usage::AC_PAN);
        assert_eq!(
            Usage::from_extended(0xFF00_0001),
            Usage::new(UsagePage::new(0xFF00), 0x0001)
        );
        assert_eq!(
            Usage::from_extended(0x0000_0030),
            Usage::new(UsagePage::new(0), 0x30)
        );
    }

    #[test]
    fn vendor_pages_are_the_top_256() {
        assert!(!UsagePage::new(0xFEFF).is_vendor_defined());
        assert!(UsagePage::new(0xFF00).is_vendor_defined());
        assert!(UsagePage::new(0xFFFF).is_vendor_defined());
        assert!(!UsagePage::GENERIC_DESKTOP.is_vendor_defined());
    }
}

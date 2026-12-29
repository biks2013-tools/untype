//! Port of Sources/UntypeCore/ExitCode.swift

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum ExitCode {
    Success = 0,
    Unknown = 1,
    Configuration = 2,
    Microphone = 3,
    ProviderAuth = 4,
    ProviderNetwork = 5,
    ProviderProtocol = 6,
}

impl ExitCode {
    /// Swift `rawValue`.
    pub const fn raw_value(self) -> i32 {
        self as i32
    }

    /// Swift `ExitCode(rawValue:)`.
    pub const fn from_raw(raw_value: i32) -> Option<Self> {
        match raw_value {
            0 => Some(Self::Success),
            1 => Some(Self::Unknown),
            2 => Some(Self::Configuration),
            3 => Some(Self::Microphone),
            4 => Some(Self::ProviderAuth),
            5 => Some(Self::ProviderNetwork),
            6 => Some(Self::ProviderProtocol),
            _ => None,
        }
    }
}

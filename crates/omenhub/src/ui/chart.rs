//! Charts of what the sensors said.

/// How far back the charts look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Range {
    #[default]
    Minute,
    TenMinutes,
    Hour,
}

impl Range {
    pub const ALL: [Range; 3] = [Range::Minute, Range::TenMinutes, Range::Hour];

    pub fn id(self) -> &'static str {
        match self {
            Range::Minute => "minute",
            Range::TenMinutes => "ten-minutes",
            Range::Hour => "hour",
        }
    }

    pub fn seconds(self) -> f64 {
        match self {
            Range::Minute => 60.0,
            Range::TenMinutes => 600.0,
            Range::Hour => 3600.0,
        }
    }
}

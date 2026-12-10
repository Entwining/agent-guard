//! Evaluation bounds.

/// Serialized event bytes, calibrated on release builds. Of the measured shapes
/// (literal arguments, data-heavy Git pathspec substitutions and repeated
/// statements, 64 KiB through 8 MiB), substitutions were slowest: 0.318 s at
/// 256 KiB, 0.631 s at 512 KiB and 1.286 s at 1 MiB. 256 KiB was the largest
/// warm size below 0.5 s (its envelope was 262,286 bytes). These timings describe
/// those shapes on that host, not a latency guarantee.
pub const MAX_INPUT_BYTES: usize = 262_144;
pub const MAX_NESTING: usize = 64;
/// Word expansions the repeats of one outermost loop may spend, together with
/// the loops nested in it. First passes are not counted, so every statement is
/// still checked once. At this bound 3 of 9,943 logged loop calls reached it,
/// none with a changed verdict; on release builds, polling loops that append
/// to a list took under 20 ms less at 512 and about 0.1 s more at 2,048.
pub const MAX_REPEATED_EXPANSIONS: usize = 1024;
/// Spellings each further word keeps in the loop pass that spends
/// `MAX_REPEATED_EXPANSIONS`; a value a loop carries into the next pass needs
/// at least two, its old and its new one. Those polling loops took the same
/// time with 2 as with 8.
pub const MAX_SPELLINGS_PAST_BUDGET: usize = 8;
/// Fields in one word expansion, above the 16,000 literal operands a command
/// is checked with, so forwarding such a list through `"$@"` keeps its verdict.
pub const MAX_EXPANSION_FIELDS: usize = 16_384;

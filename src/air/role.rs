// Adapted from WebKit Source/JavaScriptCore/b3/air/AirArg.h (Arg role queries).
// See air/WEBKIT-LICENSES for the original notice and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Arg roles that matter to temporary liveness. The predicates match AirArg.

/// GP and FP never share a register bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Bank {
    Gp,
    Fp,
}

/// How cold a use is. Defs are warm. `Cold` is below `Warm`, matching
/// `Arg::Temperature`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Temperature {
    #[default]
    Cold,
    Warm,
}

/// Which side of an instruction a role occupies, matching `Arg::Timing`.
///
/// `OnlyEarly` is before the instruction's work. `OnlyLate` is after it.
/// `EarlyAndLate` covers both, which is a combined use and def or a scratch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Timing {
    OnlyEarly,
    OnlyLate,
    EarlyAndLate,
}

/// What an instruction does with one temporary.
///
/// Early roles happen before the instruction's work and late roles after it.
/// `UseDef` reads early and writes late. `Scratch` kills the old value early
/// and still needs the register late. `ZDef` zeroes the high bits of a narrow
/// def; liveness still treats that as a full def of the temporary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Use,
    ColdUse,
    LateUse,
    LateColdUse,
    Def,
    ZDef,
    UseDef,
    UseZDef,
    EarlyDef,
    EarlyZDef,
    Scratch,
}

impl Role {
    pub const fn is_any_use(self) -> bool {
        matches!(
            self,
            Self::Use
                | Self::ColdUse
                | Self::UseDef
                | Self::UseZDef
                | Self::LateUse
                | Self::LateColdUse
                | Self::Scratch
        )
    }

    pub const fn is_cold_use(self) -> bool {
        matches!(self, Self::ColdUse | Self::LateColdUse)
    }

    pub const fn is_warm_use(self) -> bool {
        self.is_any_use() && !self.is_cold_use()
    }

    pub const fn is_early_use(self) -> bool {
        matches!(
            self,
            Self::Use | Self::ColdUse | Self::UseDef | Self::UseZDef
        )
    }

    pub const fn is_late_use(self) -> bool {
        matches!(self, Self::LateUse | Self::LateColdUse | Self::Scratch)
    }

    pub const fn is_any_def(self) -> bool {
        matches!(
            self,
            Self::Def
                | Self::UseDef
                | Self::ZDef
                | Self::UseZDef
                | Self::EarlyDef
                | Self::EarlyZDef
                | Self::Scratch
        )
    }

    pub const fn is_early_def(self) -> bool {
        matches!(self, Self::EarlyDef | Self::EarlyZDef | Self::Scratch)
    }

    pub const fn is_late_def(self) -> bool {
        matches!(self, Self::Def | Self::UseDef | Self::ZDef | Self::UseZDef)
    }

    pub const fn is_zdef(self) -> bool {
        matches!(self, Self::ZDef | Self::UseZDef | Self::EarlyZDef)
    }

    pub const fn temperature(self) -> Temperature {
        if self.is_cold_use() {
            Temperature::Cold
        } else {
            Temperature::Warm
        }
    }

    /// `Arg::timing`. `UseAddr` is not a temporary role in this port.
    pub const fn timing(self) -> Timing {
        match self {
            Self::Use | Self::ColdUse | Self::EarlyDef | Self::EarlyZDef => Timing::OnlyEarly,
            Self::LateUse | Self::LateColdUse | Self::Def | Self::ZDef => Timing::OnlyLate,
            Self::UseDef | Self::UseZDef | Self::Scratch => Timing::EarlyAndLate,
        }
    }

    /// `Arg::temperature(role) >= minimum`.
    pub const fn accepts(self, minimum: Temperature) -> bool {
        match minimum {
            Temperature::Cold => true,
            Temperature::Warm => !self.is_cold_use(),
        }
    }
}

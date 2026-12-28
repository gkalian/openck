// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0. If a copy of
// the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//! Fixes to the xEdit condition function table from the CK's own table (2026-12-04, docs/formats/conditions.md). The
//! CK table has 0x50 bytes per function: name, number 0x1000 + index, parameter count and types. It differs from xEdit
//! in the names of six functions and the parameters of two; other differences refine types and do not affect parsing.

use crate::ConditionFunction;

/// Type numbers in [`crate::CONDITION_PARAM_TYPES`].
const FACTION_NULL: u8 = 34;
const PERK: u8 = 47;

pub(crate) static CK_FUNCTIONS: &[ConditionFunction] = &[
    // The CK has no parameter 2 (it is 0 in all 1022 conditions of Skyrim.esm).
    ConditionFunction { index: 448, name: "HasPerk", params: [PERK, 0, 0] },
    // xEdit has no parameters; the CK has "Faction (Optional)" (set in 8 conditions of Skyrim.esm).
    ConditionFunction { index: 497, name: "CanPayCrimeGold", params: [FACTION_NULL, 0, 0] },
    // Names the CK shows.
    ConditionFunction { index: 519, name: "GetIsLockBroken", params: [0, 0, 0] },
    ConditionFunction { index: 638, name: "IsInFriendStatewithPlayer", params: [0, 0, 0] },
    ConditionFunction { index: 680, name: "GetActivationHeight", params: [0, 0, 0] },
    ConditionFunction { index: 681, name: "EPModSkillUsage_IsAdvanceSkill", params: [9, 0, 0] },
    ConditionFunction { index: 725, name: "GetKnockStateEnum", params: [0, 0, 0] },
    ConditionFunction { index: 732, name: "IsFlyingMountPatrolQueued", params: [0, 0, 0] },
];

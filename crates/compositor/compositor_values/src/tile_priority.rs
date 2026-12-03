//! Source: cc/tiles/tile_priority.h:66-80 (TileMemoryLimitPolicy), a value of
//! GlobalStateThatImpactsTilePriority named by ManagedMemoryPolicy. Moved
//! from compositor_tile, which re-exports it.

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TileMemoryLimitPolicy {
    ALLOW_NOTHING = 0,
    ALLOW_ABSOLUTE_MINIMUM = 1,
    ALLOW_PREPAINT_ONLY = 2,
    ALLOW_ANYTHING = 3,
}

pub fn TileMemoryLimitPolicyToString(policy: TileMemoryLimitPolicy) -> &'static str {
    match policy {
        TileMemoryLimitPolicy::ALLOW_NOTHING => "ALLOW_NOTHING",
        TileMemoryLimitPolicy::ALLOW_ABSOLUTE_MINIMUM => "ALLOW_ABSOLUTE_MINIMUM",
        TileMemoryLimitPolicy::ALLOW_PREPAINT_ONLY => "ALLOW_PREPAINT_ONLY",
        TileMemoryLimitPolicy::ALLOW_ANYTHING => "ALLOW_ANYTHING",
    }
}

pub fn IsTileMemoryLimitPolicyMoreRestictive(
    policy1: TileMemoryLimitPolicy,
    policy2: TileMemoryLimitPolicy,
) -> bool {
    policy1 < policy2
}

// Source: cc/tiles/tile_priority.h:86-99. The scheduler state machine and
// the tile manager name the same enum (cc/scheduler/scheduler_state_machine.h
// includes cc/tiles/tile_priority.h); moved from compositor_tile, which
// re-exports it.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TreePriority {
    SAME_PRIORITY_FOR_BOTH_TREES,
    SMOOTHNESS_TAKES_PRIORITY,
    NEW_CONTENT_TAKES_PRIORITY,
}

pub const LAST_TREE_PRIORITY: TreePriority = TreePriority::NEW_CONTENT_TAKES_PRIORITY;

pub fn TreePriorityToString(priority: TreePriority) -> &'static str {
    match priority {
        TreePriority::SAME_PRIORITY_FOR_BOTH_TREES => "SAME_PRIORITY_FOR_BOTH_TREES",
        TreePriority::SMOOTHNESS_TAKES_PRIORITY => "SMOOTHNESS_TAKES_PRIORITY",
        TreePriority::NEW_CONTENT_TAKES_PRIORITY => "NEW_CONTENT_TAKES_PRIORITY",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtozeroTreePriority {
    TREE_PRIORITY_UNSPECIFIED,
    TREE_PRIORITY_SAME_PRIORITY_FOR_BOTH_TREES,
    TREE_PRIORITY_SMOOTHNESS_TAKES_PRIORITY,
    TREE_PRIORITY_NEW_CONTENT_TAKES_PRIORITY,
}

pub fn TreePriorityToProtozeroEnum(priority: TreePriority) -> ProtozeroTreePriority {
    match priority {
        TreePriority::SAME_PRIORITY_FOR_BOTH_TREES => {
            ProtozeroTreePriority::TREE_PRIORITY_SAME_PRIORITY_FOR_BOTH_TREES
        }
        TreePriority::SMOOTHNESS_TAKES_PRIORITY => {
            ProtozeroTreePriority::TREE_PRIORITY_SMOOTHNESS_TAKES_PRIORITY
        }
        TreePriority::NEW_CONTENT_TAKES_PRIORITY => {
            ProtozeroTreePriority::TREE_PRIORITY_NEW_CONTENT_TAKES_PRIORITY
        }
    }
}


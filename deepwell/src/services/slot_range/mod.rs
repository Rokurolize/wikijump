mod service;
mod structs;

pub use self::service::{
    MAX_SLOT_RANGE_SPAN, SlotRangeService, format_slot_slug, pick_random_available_slot,
    validate_slot_range_bounds,
};
pub use self::structs::{
    CreatePageInRandomSlot, CreateSlotRange, PickRandomSlotOutput, UpdateSlotRange,
};

//! Touch-action regions used by compositor hit testing.

use crate::touch_action::TouchAction;
use compositor_tree::geometry::Rect;
use compositor_tree::region::Region;
use std::collections::BTreeMap;

#[derive(Clone, Default)]
// Source: cc/layers/touch_action_region.h
pub struct TouchActionRegion {
    map_: BTreeMap<TouchAction, Region>,
}

impl TouchActionRegion {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn Union(&mut self, touch_action: TouchAction, rect: &Rect) {
        self.map_.entry(touch_action).or_default().Union(rect);
    }

    pub fn GetAllRegions(&self) -> Region {
        let mut all_regions = Region::default();
        for region in self.map_.values() {
            all_regions.Union(region);
        }
        all_regions
    }

    pub fn GetRegionForTouchAction(&self, touch_action: TouchAction) -> &Region {
        self.map_.get(&touch_action).unwrap_or_else(|| Region::Empty())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&TouchAction, &Region)> {
        self.map_.iter()
    }

    pub fn IsEmpty(&self) -> bool {
        self.map_.is_empty()
    }

    pub fn GetAllowedTouchAction(&self, touch_rect: &Rect) -> TouchAction {
        let mut allowed_touch_action = TouchAction::kAuto;
        let non_empty_touch_rect = Rect::FromXYWH(
            touch_rect.x(),
            touch_rect.y(),
            touch_rect.width().max(1),
            touch_rect.height().max(1),
        );
        for (touch_action, region) in &self.map_ {
            if region.Intersects(&non_empty_touch_rect) {
                allowed_touch_action &= *touch_action;
            }
        }
        allowed_touch_action
    }
}

impl PartialEq for TouchActionRegion {
    fn eq(&self, other: &Self) -> bool {
        self.map_.len() == other.map_.len()
            && self.map_.iter().all(|(action, region)| {
                other
                    .map_
                    .get(action)
                    .is_some_and(|other_region| region.Equals(other_region))
            })
    }
}

impl Eq for TouchActionRegion {}

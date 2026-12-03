// Copyright 2013 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

//! Port of a focused set of cc/base/tiling_data_unittest.cc cases (Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). Each TEST_P runs over the four
//! INSTANTIATE_TEST_SUITE_P offsets (tiling_data_unittest.cc:121-126).

#![allow(non_snake_case)]

// layout_style declares untranslated symbols that layout_base provides at
// link time (paint_artifact -> paint_input_types -> layout_style).

use layout_base as _;
use compositor_tile::tiling_data::{DifferenceIterator, Iterator as TilingIterator, TilingData};
use compositor_tree::geometry::{Rect, Size, Vector2d};

// Source: cc/base/tiling_data_unittest.cc:121-126
const OFFSETS: [Vector2d; 4] = [
    Vector2d { x: 0, y: 0 },
    Vector2d { x: 50, y: 100 },
    Vector2d { x: 17, y: 31 },
    Vector2d { x: 10000, y: 15000 },
];

// Source: cc/base/tiling_data_unittest.cc:109-119 (TilingDataTest fixture).
#[derive(Clone, Copy)]
struct Offset(Vector2d);

impl Offset {
    fn OffsetX(self, x: i32) -> i32 {
        x + self.0.x
    }
    fn OffsetY(self, y: i32) -> i32 {
        y + self.0.y
    }
    fn OffsetRect(self, w: i32, h: i32) -> Rect {
        self.OffsetRect4(0, 0, w, h)
    }
    fn OffsetRect4(self, x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect::new(self.OffsetX(x), self.OffsetY(y), w, h)
    }
}

fn offsets() -> impl std::iter::Iterator<Item = Offset> {
    OFFSETS.into_iter().map(Offset)
}

// Source: cc/base/tiling_data_unittest.cc:16-28
fn NumTiles(max_texture_size: Size, tiling_rect: Rect, border_texels: i32) -> i32 {
    let tiling = TilingData::new(&max_texture_size, &tiling_rect, border_texels);
    let num_tiles = tiling.num_tiles_x() * tiling.num_tiles_y();

    // Assert no overflow.
    assert!(num_tiles >= 0);
    if num_tiles > 0 {
        assert_eq!(num_tiles / tiling.num_tiles_x(), tiling.num_tiles_y());
    }

    num_tiles
}

// Source: cc/base/tiling_data_unittest.cc:30-36
fn XIndex(max_texture_size: Size, tiling_rect: Rect, border_texels: i32, x_coord: i32) -> i32 {
    let tiling = TilingData::new(&max_texture_size, &tiling_rect, border_texels);
    tiling.TileXIndexFromSrcCoord(x_coord)
}

// Source: cc/base/tiling_data_unittest.cc:94-100
fn SizeX(max_texture_size: Size, tiling_rect: Rect, border_texels: i32, x_index: i32) -> i32 {
    let tiling = TilingData::new(&max_texture_size, &tiling_rect, border_texels);
    tiling.TileSizeX(x_index)
}

// Source: cc/base/tiling_data_unittest.cc:128-136
#[test]
fn NumTiles_NoTiling() {
    for o in offsets() {
        assert_eq!(1, NumTiles(Size::new(16, 16), o.OffsetRect(16, 16), 0));
        assert_eq!(1, NumTiles(Size::new(16, 16), o.OffsetRect(15, 15), 1));
        assert_eq!(1, NumTiles(Size::new(16, 16), o.OffsetRect(16, 16), 1));
        assert_eq!(1, NumTiles(Size::new(16, 16), o.OffsetRect(1, 16), 0));
        assert_eq!(1, NumTiles(Size::new(15, 15), o.OffsetRect(15, 15), 1));
        assert_eq!(1, NumTiles(Size::new(32, 16), o.OffsetRect(32, 16), 0));
        assert_eq!(1, NumTiles(Size::new(32, 16), o.OffsetRect(32, 16), 1));
    }
}

// Source: cc/base/tiling_data_unittest.cc:138-186
#[test]
fn NumTiles_TilingNoBorders() {
    for o in offsets() {
        assert_eq!(0, NumTiles(Size::new(0, 0), o.OffsetRect(0, 0), 0));
        assert_eq!(0, NumTiles(Size::new(0, 0), o.OffsetRect(4, 0), 0));
        assert_eq!(0, NumTiles(Size::new(0, 0), o.OffsetRect(0, 4), 0));
        assert_eq!(0, NumTiles(Size::new(4, 4), o.OffsetRect(4, 0), 0));
        assert_eq!(0, NumTiles(Size::new(4, 4), o.OffsetRect(0, 4), 0));
        assert_eq!(0, NumTiles(Size::new(0, 0), o.OffsetRect(1, 1), 0));
        assert_eq!(1, NumTiles(Size::new(1, 1), o.OffsetRect(1, 1), 0));
        assert_eq!(2, NumTiles(Size::new(1, 1), o.OffsetRect(1, 2), 0));
        assert_eq!(2, NumTiles(Size::new(1, 1), o.OffsetRect(2, 1), 0));
        assert_eq!(1, NumTiles(Size::new(2, 2), o.OffsetRect(1, 1), 0));
        assert_eq!(1, NumTiles(Size::new(2, 2), o.OffsetRect(1, 2), 0));
        assert_eq!(1, NumTiles(Size::new(2, 2), o.OffsetRect(2, 1), 0));
        assert_eq!(1, NumTiles(Size::new(2, 2), o.OffsetRect(2, 2), 0));
        assert_eq!(1, NumTiles(Size::new(3, 3), o.OffsetRect(3, 3), 0));
        assert_eq!(1, NumTiles(Size::new(4, 4), o.OffsetRect(1, 4), 0));
        assert_eq!(1, NumTiles(Size::new(4, 4), o.OffsetRect(2, 4), 0));
        assert_eq!(1, NumTiles(Size::new(4, 4), o.OffsetRect(3, 4), 0));
        assert_eq!(1, NumTiles(Size::new(4, 4), o.OffsetRect(4, 4), 0));
        assert_eq!(2, NumTiles(Size::new(4, 4), o.OffsetRect(5, 4), 0));
        assert_eq!(2, NumTiles(Size::new(4, 4), o.OffsetRect(6, 4), 0));
        assert_eq!(2, NumTiles(Size::new(4, 4), o.OffsetRect(7, 4), 0));
        assert_eq!(2, NumTiles(Size::new(4, 4), o.OffsetRect(8, 4), 0));
        assert_eq!(3, NumTiles(Size::new(4, 4), o.OffsetRect(9, 4), 0));
        assert_eq!(3, NumTiles(Size::new(4, 4), o.OffsetRect(10, 4), 0));
        assert_eq!(3, NumTiles(Size::new(4, 4), o.OffsetRect(11, 4), 0));
        assert_eq!(1, NumTiles(Size::new(5, 5), o.OffsetRect(1, 5), 0));
        assert_eq!(1, NumTiles(Size::new(5, 5), o.OffsetRect(2, 5), 0));
        assert_eq!(1, NumTiles(Size::new(5, 5), o.OffsetRect(3, 5), 0));
        assert_eq!(1, NumTiles(Size::new(5, 5), o.OffsetRect(4, 5), 0));
        assert_eq!(1, NumTiles(Size::new(5, 5), o.OffsetRect(5, 5), 0));
        assert_eq!(2, NumTiles(Size::new(5, 5), o.OffsetRect(6, 5), 0));
        assert_eq!(2, NumTiles(Size::new(5, 5), o.OffsetRect(7, 5), 0));
        assert_eq!(2, NumTiles(Size::new(5, 5), o.OffsetRect(8, 5), 0));
        assert_eq!(2, NumTiles(Size::new(5, 5), o.OffsetRect(9, 5), 0));
        assert_eq!(2, NumTiles(Size::new(5, 5), o.OffsetRect(10, 5), 0));
        assert_eq!(3, NumTiles(Size::new(5, 5), o.OffsetRect(11, 5), 0));
        assert_eq!(1, NumTiles(Size::new(16, 16), o.OffsetRect(16, 16), 0));
        assert_eq!(1, NumTiles(Size::new(17, 17), o.OffsetRect(16, 16), 0));
        assert_eq!(4, NumTiles(Size::new(15, 15), o.OffsetRect(16, 16), 0));
        assert_eq!(4, NumTiles(Size::new(8, 8), o.OffsetRect(16, 16), 0));
        assert_eq!(6, NumTiles(Size::new(8, 8), o.OffsetRect(17, 16), 0));
        assert_eq!(8, NumTiles(Size::new(5, 8), o.OffsetRect(17, 16), 0));
    }
}

// Source: cc/base/tiling_data_unittest.cc:188-237
#[test]
fn NumTiles_TilingWithBorders() {
    for o in offsets() {
        assert_eq!(0, NumTiles(Size::new(0, 0), o.OffsetRect(0, 0), 1));
        assert_eq!(0, NumTiles(Size::new(0, 0), o.OffsetRect(4, 0), 1));
        assert_eq!(0, NumTiles(Size::new(0, 0), o.OffsetRect(0, 4), 1));
        assert_eq!(0, NumTiles(Size::new(4, 4), o.OffsetRect(4, 0), 1));
        assert_eq!(0, NumTiles(Size::new(4, 4), o.OffsetRect(0, 4), 1));
        assert_eq!(0, NumTiles(Size::new(0, 0), o.OffsetRect(1, 1), 1));
        assert_eq!(1, NumTiles(Size::new(1, 1), o.OffsetRect(1, 1), 1));
        assert_eq!(0, NumTiles(Size::new(1, 1), o.OffsetRect(1, 2), 1));
        assert_eq!(0, NumTiles(Size::new(1, 1), o.OffsetRect(2, 1), 1));
        assert_eq!(1, NumTiles(Size::new(2, 2), o.OffsetRect(1, 1), 1));
        assert_eq!(1, NumTiles(Size::new(2, 2), o.OffsetRect(1, 2), 1));
        assert_eq!(1, NumTiles(Size::new(2, 2), o.OffsetRect(2, 1), 1));
        assert_eq!(1, NumTiles(Size::new(2, 2), o.OffsetRect(2, 2), 1));
        assert_eq!(1, NumTiles(Size::new(3, 3), o.OffsetRect(1, 3), 1));
        assert_eq!(1, NumTiles(Size::new(3, 3), o.OffsetRect(2, 3), 1));
        assert_eq!(1, NumTiles(Size::new(3, 3), o.OffsetRect(3, 3), 1));
        assert_eq!(2, NumTiles(Size::new(3, 3), o.OffsetRect(4, 3), 1));
        assert_eq!(3, NumTiles(Size::new(3, 3), o.OffsetRect(5, 3), 1));
        assert_eq!(4, NumTiles(Size::new(3, 3), o.OffsetRect(6, 3), 1));
        assert_eq!(5, NumTiles(Size::new(3, 3), o.OffsetRect(7, 3), 1));
        assert_eq!(1, NumTiles(Size::new(4, 4), o.OffsetRect(1, 4), 1));
        assert_eq!(1, NumTiles(Size::new(4, 4), o.OffsetRect(2, 4), 1));
        assert_eq!(1, NumTiles(Size::new(4, 4), o.OffsetRect(3, 4), 1));
        assert_eq!(1, NumTiles(Size::new(4, 4), o.OffsetRect(4, 4), 1));
        assert_eq!(2, NumTiles(Size::new(4, 4), o.OffsetRect(5, 4), 1));
        assert_eq!(2, NumTiles(Size::new(4, 4), o.OffsetRect(6, 4), 1));
        assert_eq!(3, NumTiles(Size::new(4, 4), o.OffsetRect(7, 4), 1));
        assert_eq!(3, NumTiles(Size::new(4, 4), o.OffsetRect(8, 4), 1));
        assert_eq!(4, NumTiles(Size::new(4, 4), o.OffsetRect(9, 4), 1));
        assert_eq!(4, NumTiles(Size::new(4, 4), o.OffsetRect(10, 4), 1));
        assert_eq!(5, NumTiles(Size::new(4, 4), o.OffsetRect(11, 4), 1));
        assert_eq!(1, NumTiles(Size::new(5, 5), o.OffsetRect(1, 5), 1));
        assert_eq!(1, NumTiles(Size::new(5, 5), o.OffsetRect(2, 5), 1));
        assert_eq!(1, NumTiles(Size::new(5, 5), o.OffsetRect(3, 5), 1));
        assert_eq!(1, NumTiles(Size::new(5, 5), o.OffsetRect(4, 5), 1));
        assert_eq!(1, NumTiles(Size::new(5, 5), o.OffsetRect(5, 5), 1));
        assert_eq!(2, NumTiles(Size::new(5, 5), o.OffsetRect(6, 5), 1));
        assert_eq!(2, NumTiles(Size::new(5, 5), o.OffsetRect(7, 5), 1));
        assert_eq!(2, NumTiles(Size::new(5, 5), o.OffsetRect(8, 5), 1));
        assert_eq!(3, NumTiles(Size::new(5, 5), o.OffsetRect(9, 5), 1));
        assert_eq!(3, NumTiles(Size::new(5, 5), o.OffsetRect(10, 5), 1));
        assert_eq!(3, NumTiles(Size::new(5, 5), o.OffsetRect(11, 5), 1));
        assert_eq!(30, NumTiles(Size::new(8, 5), o.OffsetRect(16, 32), 1));
    }
}

// Source: cc/base/tiling_data_unittest.cc:239-289
#[test]
fn TileXIndexFromSrcCoord() {
    for o in offsets() {
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 0, o.OffsetX(0)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 0, o.OffsetX(1)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 0, o.OffsetX(2)));
        assert_eq!(1, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 0, o.OffsetX(3)));
        assert_eq!(1, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 0, o.OffsetX(4)));
        assert_eq!(1, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 0, o.OffsetX(5)));
        assert_eq!(2, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 0, o.OffsetX(6)));
        assert_eq!(2, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 0, o.OffsetX(7)));
        assert_eq!(2, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 0, o.OffsetX(8)));
        assert_eq!(3, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 0, o.OffsetX(9)));
        assert_eq!(3, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 0, o.OffsetX(10)));
        assert_eq!(3, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 0, o.OffsetX(11)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 1, o.OffsetX(0)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 1, o.OffsetX(1)));
        assert_eq!(1, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 1, o.OffsetX(2)));
        assert_eq!(2, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 1, o.OffsetX(3)));
        assert_eq!(3, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 1, o.OffsetX(4)));
        assert_eq!(4, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 1, o.OffsetX(5)));
        assert_eq!(5, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 1, o.OffsetX(6)));
        assert_eq!(6, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 1, o.OffsetX(7)));
        assert_eq!(7, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 1, o.OffsetX(8)));
        assert_eq!(7, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 1, o.OffsetX(9)));
        assert_eq!(7, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 1, o.OffsetX(10)));
        assert_eq!(7, XIndex(Size::new(3, 3), o.OffsetRect(10, 10), 1, o.OffsetX(11)));
        assert_eq!(0, XIndex(Size::new(1, 1), o.OffsetRect(1, 1), 0, o.OffsetX(0)));
        assert_eq!(0, XIndex(Size::new(2, 2), o.OffsetRect(2, 2), 0, o.OffsetX(0)));
        assert_eq!(0, XIndex(Size::new(2, 2), o.OffsetRect(2, 2), 0, o.OffsetX(1)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(3, 3), 0, o.OffsetX(0)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(3, 3), 0, o.OffsetX(1)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(3, 3), 0, o.OffsetX(2)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(4, 3), 0, o.OffsetX(0)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(4, 3), 0, o.OffsetX(1)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(4, 3), 0, o.OffsetX(2)));
        assert_eq!(1, XIndex(Size::new(3, 3), o.OffsetRect(4, 3), 0, o.OffsetX(3)));
        assert_eq!(0, XIndex(Size::new(1, 1), o.OffsetRect(1, 1), 1, o.OffsetX(0)));
        assert_eq!(0, XIndex(Size::new(2, 2), o.OffsetRect(2, 2), 1, o.OffsetX(0)));
        assert_eq!(0, XIndex(Size::new(2, 2), o.OffsetRect(2, 2), 1, o.OffsetX(1)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(3, 3), 1, o.OffsetX(0)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(3, 3), 1, o.OffsetX(1)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(3, 3), 1, o.OffsetX(2)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(4, 3), 1, o.OffsetX(0)));
        assert_eq!(0, XIndex(Size::new(3, 3), o.OffsetRect(4, 3), 1, o.OffsetX(1)));
        assert_eq!(1, XIndex(Size::new(3, 3), o.OffsetRect(4, 3), 1, o.OffsetX(2)));
        assert_eq!(1, XIndex(Size::new(3, 3), o.OffsetRect(4, 3), 1, o.OffsetX(3)));
    }
}

// Source: cc/base/tiling_data_unittest.cc:727-751
#[test]
fn TileSizeX() {
    for o in offsets() {
        assert_eq!(5, SizeX(Size::new(5, 5), o.OffsetRect(5, 5), 0, 0));
        assert_eq!(5, SizeX(Size::new(5, 5), o.OffsetRect(5, 5), 1, 0));
        assert_eq!(5, SizeX(Size::new(5, 5), o.OffsetRect(6, 6), 0, 0));
        assert_eq!(1, SizeX(Size::new(5, 5), o.OffsetRect(6, 6), 0, 1));
        assert_eq!(4, SizeX(Size::new(5, 5), o.OffsetRect(6, 6), 1, 0));
        assert_eq!(2, SizeX(Size::new(5, 5), o.OffsetRect(6, 6), 1, 1));
        assert_eq!(5, SizeX(Size::new(5, 5), o.OffsetRect(8, 8), 0, 0));
        assert_eq!(3, SizeX(Size::new(5, 5), o.OffsetRect(8, 8), 0, 1));
        assert_eq!(4, SizeX(Size::new(5, 5), o.OffsetRect(8, 8), 1, 0));
        assert_eq!(4, SizeX(Size::new(5, 5), o.OffsetRect(8, 8), 1, 1));
        assert_eq!(5, SizeX(Size::new(5, 5), o.OffsetRect(10, 10), 0, 0));
        assert_eq!(5, SizeX(Size::new(5, 5), o.OffsetRect(10, 10), 0, 1));
        assert_eq!(4, SizeX(Size::new(5, 5), o.OffsetRect(10, 10), 1, 0));
        assert_eq!(3, SizeX(Size::new(5, 5), o.OffsetRect(10, 10), 1, 1));
        assert_eq!(3, SizeX(Size::new(5, 5), o.OffsetRect(10, 10), 1, 2));
        assert_eq!(4, SizeX(Size::new(5, 5), o.OffsetRect(11, 11), 1, 2));
        assert_eq!(3, SizeX(Size::new(5, 5), o.OffsetRect(12, 12), 1, 2));
        assert_eq!(3, SizeX(Size::new(5, 9), o.OffsetRect(12, 17), 1, 2));
    }
}

// Source: cc/base/tiling_data_unittest.cc:887-911
#[test]
fn SetTilingSize() {
    for o in offsets() {
        let mut data = TilingData::new(&Size::new(5, 5), &o.OffsetRect(5, 5), 0);
        assert_eq!(o.OffsetRect(5, 5), *data.tiling_rect());
        assert_eq!(1, data.num_tiles_x());
        assert_eq!(5, data.TileSizeX(0));
        assert_eq!(1, data.num_tiles_y());
        assert_eq!(5, data.TileSizeY(0));

        data.SetTilingRect(&o.OffsetRect(6, 5));
        assert_eq!(o.OffsetRect(6, 5), *data.tiling_rect());
        assert_eq!(2, data.num_tiles_x());
        assert_eq!(5, data.TileSizeX(0));
        assert_eq!(1, data.TileSizeX(1));
        assert_eq!(1, data.num_tiles_y());
        assert_eq!(5, data.TileSizeY(0));

        data.SetTilingRect(&o.OffsetRect(5, 12));
        assert_eq!(o.OffsetRect(5, 12), *data.tiling_rect());
        assert_eq!(1, data.num_tiles_x());
        assert_eq!(5, data.TileSizeX(0));
        assert_eq!(3, data.num_tiles_y());
        assert_eq!(5, data.TileSizeY(0));
        assert_eq!(5, data.TileSizeY(1));
        assert_eq!(2, data.TileSizeY(2));
    }
}

// Source: cc/base/tiling_data_unittest.cc:939-963
#[test]
fn SetMaxTextureSizeBorders() {
    for o in offsets() {
        let mut data = TilingData::new(&Size::new(8, 8), &o.OffsetRect(16, 32), 1);
        assert_eq!(3, data.num_tiles_x());
        assert_eq!(5, data.num_tiles_y());

        data.SetMaxTextureSize(&Size::new(32, 32));
        assert_eq!(Size::new(32, 32), data.max_texture_size());
        assert_eq!(1, data.num_tiles_x());
        assert_eq!(1, data.num_tiles_y());

        data.SetMaxTextureSize(&Size::new(2, 2));
        assert_eq!(Size::new(2, 2), data.max_texture_size());
        assert_eq!(0, data.num_tiles_x());
        assert_eq!(0, data.num_tiles_y());

        data.SetMaxTextureSize(&Size::new(5, 5));
        assert_eq!(Size::new(5, 5), data.max_texture_size());
        assert_eq!(5, data.num_tiles_x());
        assert_eq!(10, data.num_tiles_y());

        data.SetMaxTextureSize(&Size::new(8, 5));
        assert_eq!(Size::new(8, 5), data.max_texture_size());
        assert_eq!(3, data.num_tiles_x());
        assert_eq!(10, data.num_tiles_y());
    }
}

// Source: cc/base/tiling_data_unittest.cc:1014-1033
#[test]
fn Assignment() {
    for o in offsets() {
        {
            let source = TilingData::new(&Size::new(8, 8), &o.OffsetRect(16, 32), 1);
            let dest = source;
            assert_eq!(source.border_texels(), dest.border_texels());
            assert_eq!(source.max_texture_size(), dest.max_texture_size());
            assert_eq!(source.num_tiles_x(), dest.num_tiles_x());
            assert_eq!(source.num_tiles_y(), dest.num_tiles_y());
            assert_eq!(source.tiling_rect(), dest.tiling_rect());
        }
        {
            let source = TilingData::new(&Size::new(7, 3), &o.OffsetRect(6, 100), 0);
            let dest = source.clone();
            assert_eq!(source.border_texels(), dest.border_texels());
            assert_eq!(source.max_texture_size(), dest.max_texture_size());
            assert_eq!(source.num_tiles_x(), dest.num_tiles_x());
            assert_eq!(source.num_tiles_y(), dest.num_tiles_y());
            assert_eq!(source.tiling_rect(), dest.tiling_rect());
        }
    }
}

// Source: cc/base/tiling_data_unittest.cc:1125-1205
fn TestIterate(
    data: &TilingData,
    rect: Rect,
    expect_left: i32,
    expect_top: i32,
    expect_right: i32,
    expect_bottom: i32,
    include_borders: bool,
) {
    assert!(expect_left >= 0);
    assert!(expect_top >= 0);
    assert!(expect_right < data.num_tiles_x());
    assert!(expect_bottom < data.num_tiles_y());

    let trace = format!(
        "TilingData: max_texture_size={:?}, tiling_rect={:?}, border_texels={}; rect: {:?}; \
         expected(left,top,right,bottom): {},{},{},{}; include_borders: {}",
        data.max_texture_size(),
        data.tiling_rect(),
        data.border_texels(),
        rect,
        expect_left,
        expect_top,
        expect_right,
        expect_bottom,
        include_borders
    );

    let mut original_expected: Vec<(i32, i32)> = Vec::new();
    for x in 0..data.num_tiles_x() {
        for y in 0..data.num_tiles_y() {
            let bounds = if include_borders {
                data.TileBoundsWithBorder(x, y)
            } else {
                data.TileBounds(x, y)
            };
            if x >= expect_left && x <= expect_right && y >= expect_top && y <= expect_bottom {
                assert!(bounds.Intersects(rect), "{trace}; x:{x} y:{y} bounds:{bounds:?}");
                original_expected.push((x, y));
            } else {
                assert!(!bounds.Intersects(rect), "{trace}; x:{x} y:{y} bounds:{bounds:?}");
            }
        }
    }

    // Verify with vanilla iterator.
    {
        let mut expected = original_expected.clone();
        let mut iter = TilingIterator::new(data, &rect, include_borders);
        while iter.IsValid() {
            let index = iter.index();
            let position = expected.iter().position(|e| *e == index);
            assert!(position.is_some(), "{trace}; unexpected {index:?}");
            expected.swap_remove(position.unwrap());
            iter.Advance();
        }
        assert_eq!(0, expected.len(), "{trace}");
    }

    // Make sure this also works with a difference iterator and an empty
    // ignore. The difference iterator never includes borders, so ignore it
    // otherwise.
    if !include_borders {
        let mut expected = original_expected.clone();
        let mut iter = DifferenceIterator::new(data, &rect, &Rect::default());
        while iter.IsValid() {
            let index = iter.index();
            let position = expected.iter().position(|e| *e == index);
            assert!(position.is_some(), "{trace}; unexpected {index:?}");
            expected.swap_remove(position.unwrap());
            iter.Advance();
        }
        assert_eq!(0, expected.len(), "{trace}");
    }
}

// Source: cc/base/tiling_data_unittest.cc:1239-1249
fn TestIterateAll(
    data: &TilingData,
    rect: Rect,
    expect_left: i32,
    expect_top: i32,
    expect_right: i32,
    expect_bottom: i32,
) {
    TestIterate(data, rect, expect_left, expect_top, expect_right, expect_bottom, true);
    TestIterate(data, rect, expect_left, expect_top, expect_right, expect_bottom, false);
}

// Source: cc/base/tiling_data_unittest.cc:1251-1264
#[test]
fn IteratorNoBorderTexels() {
    for o in offsets() {
        let data = TilingData::new(&Size::new(10, 10), &o.OffsetRect(40, 25), 0);
        // X border index by src coord: [0-10), [10-20), [20, 30), [30, 40)
        // Y border index by src coord: [0-10), [10-20), [20, 25)
        TestIterateAll(&data, o.OffsetRect(40, 25), 0, 0, 3, 2);
        TestIterateAll(&data, o.OffsetRect4(15, 15, 8, 8), 1, 1, 2, 2);

        // Oversized.
        TestIterateAll(&data, o.OffsetRect4(-100, -100, 1000, 1000), 0, 0, 3, 2);
        TestIterateAll(&data, o.OffsetRect4(-100, 20, 1000, 1), 0, 2, 3, 2);
        TestIterateAll(&data, o.OffsetRect4(29, -100, 31, 1000), 2, 0, 3, 2);
        // Nonintersecting.
        TestIterateAll(&data, o.OffsetRect4(60, 80, 100, 100), 0, 0, -1, -1);
    }
}

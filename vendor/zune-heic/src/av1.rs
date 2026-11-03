//! The coded AV1 pictures of an AVIF file, for a caller that decodes them
//! (this crate decodes HEVC only). Added to the vendored copy: the container
//! reading (items, grids, rotation, crop, color boxes, the alpha plane) is
//! the one HEIC uses.

use alloc::vec::Vec;

use zune_core::bytestream::ZByteReaderTrait;

use crate::decoder::{HeifDecoder, ImageLayout};
use crate::errors::HeicErrors;
use crate::header_structs::{ColourInformation, ItemProperty};
use crate::transform::Transform;

/// One step of the file's own orientation and crop, in the order they apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageStep {
    /// Counter-clockwise by 90, 180 or 270 degrees.
    Rotate(u16),
    /// Mirror left to right.
    FlipLeftRight,
    /// Mirror top to bottom.
    FlipTopBottom,
    /// Keep this rectangle.
    Crop {
        /// First column kept.
        left:   usize,
        /// First row kept.
        top:    usize,
        /// Columns kept.
        width:  usize,
        /// Rows kept.
        height: usize
    }
}

/// A color-information (`nclx`) description: the CICP code points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nclx {
    /// Color primaries (1 = BT.709, 9 = BT.2020, 12 = Display P3).
    pub primaries: u16,
    /// Transfer characteristics (13 = sRGB, 16 = PQ, 18 = HLG).
    pub transfer:  u16,
    /// Matrix coefficients (1 = BT.709, 6 = BT.601, 9 = BT.2020).
    pub matrix:    u16,
    /// Full range (0 to 255) rather than studio range.
    pub full_range: bool
}

/// One coded AV1 picture: a whole image or one tile of a grid.
#[derive(Clone, Debug)]
pub struct Av1Tile {
    /// The picture's OBUs (the item's data, extents joined).
    pub data:        Vec<u8>,
    /// The configuration OBUs of its `av1C` box (a sequence header), which
    /// may be all that holds one.
    pub config_obus: Vec<u8>,
    /// The whole payload of its `av1C` box (4 bytes of configuration, then
    /// `config_obus`), for a caller that writes the picture into a file.
    pub config:      Vec<u8>
}

/// An AVIF image as coded: its tiles and how they are put together.
#[derive(Clone, Debug)]
pub struct Av1Image {
    /// Width of the canvas the tiles make, before `steps`.
    pub width:  usize,
    /// Height of the canvas the tiles make, before `steps`.
    pub height: usize,
    /// Tiles per row (1 for a single picture).
    pub cols:   usize,
    /// The tiles in raster order.
    pub tiles:  Vec<Av1Tile>,
    /// Rotation, mirroring and crop, in order.
    pub steps:  Vec<ImageStep>,
    /// The `nclx` color description of the image or its first tile.
    pub nclx:   Option<Nclx>,
    /// Bits per color, from the first tile's `av1C` box (8, 10 or 12).
    pub bits:   u8
}

impl<T: ZByteReaderTrait> HeifDecoder<T> {
    /// The properties associated with item `id`.
    fn properties_of(&self, id: u32) -> Vec<&ItemProperty> {
        let Some(iprp) = self.meta_section.as_ref().and_then(|m| m.iprp.as_ref()) else {
            return Vec::new();
        };
        let (Some(ipma), Some(ipco)) = (&iprp.ipma, &iprp.ipco) else {
            return Vec::new();
        };
        let Some(entry) = ipma.entries.iter().find(|e| e.item_id == id) else {
            return Vec::new();
        };
        entry
            .associations
            .iter()
            .filter_map(|a| ipco.properties.get(usize::from(a.property_index).checked_sub(1)?))
            .collect()
    }

    /// The data of item `id` (its extents joined), or an error when it is
    /// not in the file's image data.
    fn item_bytes(&self, id: u32) -> Result<Vec<u8>, HeicErrors> {
        let bad = |msg: &str| HeicErrors::Generic { msg: msg.into() };
        let meta = self.meta_section.as_ref().ok_or_else(|| bad("No meta"))?;
        let iloc = meta.iloc.as_ref().ok_or_else(|| bad("No iloc"))?;
        let mdat = self.mdat_section.as_ref().ok_or_else(|| bad("No mdat loaded"))?;
        let item = iloc
            .items
            .iter()
            .find(|i| i.item_id == id)
            .ok_or_else(|| bad("Item missing in iloc"))?;
        let mut out = Vec::new();
        for extent in &item.extents {
            let absolute = match item.construction_method {
                0 => item.base_offset + extent.offset,
                1 => {
                    let idat = meta.idat.as_ref().ok_or_else(|| bad("Missing idat"))?;
                    idat.position + item.base_offset + extent.offset
                }
                _ => return Err(bad("Unsupported construction method"))
            };
            let start = absolute
                .checked_sub(mdat.start_offset)
                .ok_or_else(|| bad("Data offset points to before the image data"))?
                as usize;
            let slice = start
                .checked_add(extent.length as usize)
                .and_then(|end| mdat.raw_data.get(start..end))
                .ok_or_else(|| bad("Extent goes out of the image data"))?;
            out.extend_from_slice(slice);
        }
        Ok(out)
    }

    fn av1_layout(&self, layout: &ImageLayout) -> Result<Av1Image, HeicErrors> {
        let mut tiles = Vec::with_capacity(layout.tile_ids.len());
        for &id in &layout.tile_ids {
            if &self.get_item_type(id) != b"av01" {
                return Err(HeicErrors::Generic {
                    msg: "The picture is not coded with AV1".into()
                });
            }
            let config = self
                .properties_of(id)
                .into_iter()
                .find_map(|p| match p {
                    ItemProperty::Av1C { payload } => Some(payload.to_vec()),
                    _ => None
                })
                .unwrap_or_default();
            let config_obus = config.get(4..).map(<[u8]>::to_vec).unwrap_or_default();
            tiles.push(Av1Tile { data: self.item_bytes(id)?, config_obus, config });
        }
        let steps = layout
            .transforms
            .iter()
            .map(|t| match *t {
                Transform::Rotate(d) => ImageStep::Rotate(d),
                Transform::FlipLeftRight => ImageStep::FlipLeftRight,
                Transform::FlipTopBottom => ImageStep::FlipTopBottom,
                Transform::Crop(c) => ImageStep::Crop {
                    left:   c.left,
                    top:    c.top,
                    width:  c.width,
                    height: c.height
                }
            })
            .collect();
        // The color description: the image's own, else its first tile's.
        let nclx = [layout.item_id, layout.tile_ids.first().copied().unwrap_or(layout.item_id)]
            .into_iter()
            .flat_map(|id| self.properties_of(id))
            .find_map(|p| match p {
                ItemProperty::Colr(ColourInformation::Nclx {
                    colour_primaries,
                    transfer_characteristics,
                    matrix_coefficients,
                    full_range_flag
                }) => Some(Nclx {
                    primaries:  *colour_primaries,
                    transfer:   *transfer_characteristics,
                    matrix:     *matrix_coefficients,
                    full_range: *full_range_flag
                }),
                _ => None
            });
        // `av1C` byte 2: bit 6 high bit depth, bit 5 twelve bit.
        let bits = layout
            .tile_ids
            .first()
            .into_iter()
            .flat_map(|&id| self.properties_of(id))
            .find_map(|p| match p {
                ItemProperty::Av1C { payload } => payload.get(2).map(|b| {
                    match (b & 0x40 != 0, b & 0x20 != 0) {
                        (true, true) => 12,
                        (true, false) => 10,
                        _ => 8
                    }
                }),
                _ => None
            })
            .unwrap_or(8);
        Ok(Av1Image {
            width: layout.width,
            height: layout.height,
            cols: layout.cols.max(1),
            tiles,
            steps,
            nclx,
            bits
        })
    }

    /// The primary image as AV1 pictures (`alpha` false), or its alpha
    /// plane's (`alpha` true; `None` when it has none). `None` too when the
    /// file's pictures are not AV1.
    ///
    /// # Errors
    /// The file's structure is damaged or its data is cut short.
    pub fn av1_image(&mut self, alpha: bool) -> Result<Option<Av1Image>, HeicErrors> {
        self.decode_headers()?;
        let layout = if alpha { self.alpha.clone() } else { self.primary.clone() };
        let Some(layout) = layout else {
            return Ok(None);
        };
        let first = layout.tile_ids.first().copied().unwrap_or(layout.item_id);
        if &self.get_item_type(first) != b"av01" {
            return Ok(None);
        }
        self.av1_layout(&layout).map(Some)
    }

    /// Image item `id` (not the primary one: a gain map, say) as AV1
    /// pictures. `None` when it is not AV1.
    ///
    /// # Errors
    /// The file's structure is damaged or its data is cut short.
    pub fn av1_item(&mut self, id: u32) -> Result<Option<Av1Image>, HeicErrors> {
        self.decode_headers()?;
        let kind = self.get_item_type(id);
        if &kind != b"av01" && &kind != b"grid" {
            return Ok(None);
        }
        let layout = self.read_layout(id)?;
        let first = layout.tile_ids.first().copied().unwrap_or(layout.item_id);
        if &self.get_item_type(first) != b"av01" {
            return Ok(None);
        }
        self.av1_layout(&layout).map(Some)
    }
}

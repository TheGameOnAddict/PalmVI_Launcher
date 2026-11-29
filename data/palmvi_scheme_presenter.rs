// SPDX-License-Identifier: GPL-3.0-or-later
mod palmvi_scheme {
    use super::*;
    use std::io::Read;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, WaitForSingleObject};

    struct Event(HANDLE);
    // A process event may be queried or signalled on any presenter thread.
    unsafe impl Send for Event {}
    unsafe impl Sync for Event {}
    impl Event {
        fn open(key: &str, access: u32) -> Option<Self> {
            let name: Vec<_> = std::env::var(key)
                .ok()?
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let handle = unsafe { OpenEventW(access, 0, name.as_ptr()) };
            (!handle.is_null()).then(|| Self(handle))
        }
    }
    impl Drop for Event {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    struct Art {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    }
    struct Sprite {
        upload: ID3D12Resource,
        width: u32,
        height: u32,
        pitch: u32,
        bands: Vec<D3D12_BOX>,
    }

    impl Art {
        fn upload(&self, host: &Host, scale: u32, format: DXGI_FORMAT) -> Option<Sprite> {
            let width = self.width * scale / 2;
            let height = self.height * scale / 2;
            let pitch = (width * colours(format)?[0].len() as u32).next_multiple_of(256);
            let mut pixels = Vec::with_capacity((width * height) as usize);
            let mut bands: Vec<D3D12_BOX> = Vec::new();
            for y in 0..height {
                let mut left = width;
                let mut right = 0;
                for x in 0..width {
                    let at = ((y * 2 / scale * self.width + x * 2 / scale) * 4) as usize;
                    let rgba = &self.rgba[at..at + 4];
                    pixels.push([rgba[0], rgba[1], rgba[2]]);
                    if rgba[3] >= 96 {
                        left = left.min(x);
                        right = x + 1;
                    }
                }
                if left >= right {
                    continue;
                }
                if let Some(prev) = bands.last_mut() {
                    if (prev.left, prev.right, prev.bottom) == (left, right, y) {
                        prev.bottom += 1;
                        continue;
                    }
                }
                bands.push(D3D12_BOX {
                    left,
                    right,
                    top: y,
                    bottom: y + 1,
                    front: 0,
                    back: 1,
                });
            }
            if bands.is_empty() {
                return None;
            }
            let bytes = palmvi_panel::encode_sprite(pixels, width as usize, format, pitch as usize);
            let (upload, mapped) = host.upload_buffer(bytes.len() as u64)?;
            // The GPU only reads this dedicated immutable buffer after initialization.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), mapped, bytes.len());
            }
            Some(Sprite {
                upload,
                width,
                height,
                pitch,
                bands,
            })
        }
    }

    pub(super) struct Hud {
        scheme: Event,
        visible: Option<Event>,
        drawn: Event,
        artwork: Vec<Art>,
        cache: std::collections::HashMap<(usize, u32, i32), Option<Sprite>>,
        driving: bool,
        changed: Option<Instant>,
        next_confirmation: Instant,
    }
    impl Hud {
        pub(super) fn open() -> Option<Self> {
            let file = std::fs::File::open(std::env::var_os("PALMVI_HUD_ART_V1")?).ok()?;
            let mut reader = std::io::BufReader::new(file);
            let mut artwork = Vec::new();
            for index in 0..4 {
                let mut dims = [0; 8];
                reader.read_exact(&mut dims).ok()?;
                let width = u32::from_le_bytes(dims[..4].try_into().ok()?);
                let height = u32::from_le_bytes(dims[4..].try_into().ok()?);
                if !(if index < 2 {
                    (width, height) == (224, 88)
                } else {
                    width == 736 && matches!(height, 180 | 298)
                }) {
                    return None;
                }
                let mut rgba = vec![0; (width * height * 4) as usize];
                reader.read_exact(&mut rgba).ok()?;
                artwork.push(Art {
                    width,
                    height,
                    rgba,
                });
            }
            let scheme = Event::open("PALMVI_SCHEME_EVENT_V1", 0x0010_0000)?;
            let visible = if std::env::var_os("PALMVI_HUD_VISIBLE_V1").is_some() {
                Some(Event::open("PALMVI_HUD_VISIBLE_V1", 0x0010_0000)?)
            } else { None };
            let drawn = Event::open("PALMVI_HUD_DRAWN_V1", 2)?;
            let driving = unsafe { WaitForSingleObject(scheme.0, 0) } == 0;
            Some(Self {
                scheme,
                visible,
                drawn,
                artwork,
                cache: Default::default(),
                driving,
                changed: None,
                next_confirmation: Instant::now(),
            })
        }
        pub(super) fn draw(
            &mut self,
            host: &Host,
            list: &HostList,
            back: &ID3D12Resource,
            width: u32,
            height: u32,
            format: DXGI_FORMAT,
        ) {
            let now = Instant::now();
            if self.visible.as_ref().is_some_and(|event| unsafe { WaitForSingleObject(event.0, 0) } != 0) {
                return;
            }
            let driving = unsafe { WaitForSingleObject(self.scheme.0, 0) } == 0;
            if driving != self.driving {
                self.driving = driving;
                self.changed = Some(now);
            }
            let expanded = self
                .changed
                .is_some_and(|t| now.duration_since(t) < Duration::from_secs(3));
            let index = usize::from(driving) + 2 * usize::from(expanded);
            let art = &self.artwork[index];
            let scale = ((height + 480) / 960).clamp(1, 3);
            if width < art.width * scale / 2 || height < art.height * scale / 2 + height / 65 {
                return;
            }
            if colours(format).is_none() {
                return;
            }
            let Some(sprite) = self
                .cache
                .entry((index, scale, format.0))
                .or_insert_with(|| art.upload(host, scale, format))
                .as_ref()
            else {
                return;
            };
            let x = (width - sprite.width) / 2;
            let y = height / 65;
            #[cfg(feature = "diagnostics")]
            let _internal = crate::replay::record::unrecorded();
            // The host calls us with this back buffer in COPY_DEST. Upload heaps remain GENERIC_READ.
            unsafe {
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&sprite.upload),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                            Offset: 0,
                            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                                Format: format,
                                Width: sprite.width,
                                Height: sprite.height,
                                Depth: 1,
                                RowPitch: sprite.pitch,
                            },
                        },
                    },
                };
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(back),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        SubresourceIndex: 0,
                    },
                };
                for band in &sprite.bands {
                    list.list.CopyTextureRegion(
                        &to,
                        x + band.left,
                        y + band.top,
                        0,
                        &from,
                        Some(band),
                    );
                }
                if now >= self.next_confirmation {
                    SetEvent(self.drawn.0);
                    self.next_confirmation = now + Duration::from_millis(250);
                }
            }
        }
    }
}

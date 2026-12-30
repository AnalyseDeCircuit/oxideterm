mod tests {
    use super::*;
    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame, RgbaImage};

    fn cursor() -> GraphicsCursor {
        GraphicsCursor {
            row: 0,
            line: 0,
            col: 0,
            cols: 80,
            rows: 24,
            cell_width: 10,
            cell_height: 20,
        }
    }

    #[test]
    fn default_cache_retains_large_pngs_but_small_explicit_cache_rejects_them() {
        let mut png = Vec::new();
        image::write_buffer_with_format(
            &mut std::io::Cursor::new(&mut png),
            &vec![127; 3840 * 2160 * 4],
            3840,
            2160,
            image::ExtendedColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .unwrap();
        let payload = BASE64.encode(png);
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        for id in 1..=9 {
            let result = ingress.advance(
                format!("\x1b_Ga=t,i={id},f=100;{payload}\x1b\\").as_bytes(),
                cursor(),
            );
            let image = result
                .events
                .iter()
                .find_map(|event| match event {
                    TerminalGraphicsEvent::ImageReady(image) => Some(image),
                    _ => None,
                })
                .expect("default cache accepts 4K pixels");
            assert_eq!(
                (image.width, image.height, image.rgba.len()),
                (3840, 2160, 33_177_600)
            );
            assert_eq!(&image.rgba[..4], &[127, 127, 127, 127]);
            assert_eq!(&image.rgba[image.rgba.len() - 4..], &[127, 127, 127, 127]);
            let deleted = result
                .events
                .iter()
                .filter_map(|event| match event {
                    TerminalGraphicsEvent::Delete { id } => *id,
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(
                deleted,
                if id == 9 {
                    vec![TerminalImageId(1)]
                } else {
                    Vec::new()
                }
            );
        }
        let mut small = GraphicsIngress::new(GraphicsOptions {
            storage_limit_mb: 16,
            ..Default::default()
        });
        let result = small.advance(
            format!("\x1b_Ga=t,i=7,f=100;{payload}\x1b\\").as_bytes(),
            cursor(),
        );
        assert!(result.events.contains(&TerminalGraphicsEvent::Respond(
            b"\x1b_Gi=7;ENOSPC:Graphics resource limit exceeded\x1b\\".to_vec()
        )));
        assert!(
            !result
                .events
                .iter()
                .any(|e| matches!(e, TerminalGraphicsEvent::ImageReady(_)))
        );
    }

    #[test]
    fn sixel_canvas_budget_rejects_repeat_and_raster_expansion_before_decode() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions {
            storage_limit_mb: 1,
            ..Default::default()
        });
        for input in [
            b"\x1bPq\"1;1;4096;4096\x1b\\".as_slice(),
            b"\x1bPq!65535~\x1b\\",
        ] {
            let result = ingress.advance(input, cursor());
            assert!(result.events.contains(&TerminalGraphicsEvent::Error(
                GraphicsError::StorageLimitExceeded.to_string()
            )));
            assert!(
                !result
                    .events
                    .iter()
                    .any(|e| matches!(e, TerminalGraphicsEvent::ImageReady(_)))
            );
        }
        assert_eq!(
            scan_sixel(
                b"\x1bPq#1;2;0;100;0!3~$#2;2;0;0;100@-!2~\x1b\\",
                DEFAULT_PIXEL_LIMIT,
                1,
                SIXEL_COLORS
            )
            .map(|s| s.width as usize * s.height as usize * 4)
            .unwrap(),
            144
        );
    }

    #[test]
    fn kitty_budget_releases_evicted_pixels_and_keeps_recent_image_usable() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions {
            storage_limit_mb: 1,
            ..GraphicsOptions::default()
        });
        let encoded = BASE64.encode(vec![127; 512 * 512 * 4]);
        let mut first = None;
        let mut deleted = Vec::new();
        for id in 1..=2 {
            let command = format!("\x1b_Ga=t,f=32,s=512,v=512,i={id};{encoded}\x1b\\");
            for event in ingress.advance(command.as_bytes(), cursor()).events {
                match event {
                    TerminalGraphicsEvent::ImageReady(image) if id == 1 => {
                        first = Some(Arc::downgrade(&image.rgba));
                    }
                    TerminalGraphicsEvent::Delete { id: Some(id) } => deleted.push(id),
                    _ => {}
                }
            }
        }
        assert!(
            first.unwrap().upgrade().is_none(),
            "eviction must release parser pixels"
        );
        assert_eq!(deleted, [TerminalImageId(1)]);
        let events = ingress
            .advance(b"\x1b_Ga=p,i=2,C=1;\x1b\\", cursor())
            .events;
        assert!(events.iter().any(|event| matches!(event,
            TerminalGraphicsEvent::Place(placement) if placement.id == TerminalImageId(2)
                && placement.source_width == 512 && placement.source_height == 512)));
        let control = ingress.options().kitty_file_transmission.clone();
        let prompt = control.authorization_prompt().unwrap();
        assert_eq!(ingress.set_limits(GraphicsLimits { pixel_limit: 1, storage_limit_mb: 0 }),
            [TerminalGraphicsEvent::Delete { id: None }]);
        let result = ingress.advance(b"before\x1b_Ga=t,f=32,s=1,v=1,i=3,m=1;/wAA\x1b\\", cursor());
        assert_eq!(result.terminal_bytes, b"before");
        assert!(result.events.is_empty());
        let result = ingress.advance(b"\x1b_Gm=0;/w==\x1b\\after", cursor());
        assert_eq!(result.terminal_bytes, b"after");
        assert_eq!(result.events, [TerminalGraphicsEvent::Respond(
            b"\x1b_Gi=3;ENOSPC:Graphics resource limit exceeded\x1b\\".to_vec()
        )]);
        ingress.set_limits(GraphicsLimits { pixel_limit: 1024, storage_limit_mb: 1 });
        assert!(prompt.resolve(true).unwrap());
        let result = ingress.advance(b"\x1b_Ga=t,f=32,s=1,v=1,i=4;/wAA/w==\x1b\\", cursor());
        assert!(result.events.iter().any(|event| matches!(event,
            TerminalGraphicsEvent::ImageReady(image) if image.rgba.as_ref() == [255, 0, 0, 255])));
    }

    #[test]
    fn terminal_output_is_borrowed_but_split_protocol_payload_is_consumed() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        for plain in [
            "❯ 2025-2026春季毕设安排.pdf\r\n".as_bytes(),
            b"\x1b[31mcolored\x1b[0m\r\n",
            b"\x1b[1;2;3;4;5;7;8;9;22;23;24;25;27;28;29;38;5;42mX\x1b[0m",
            b"\x1b(0line\x1b(B",
        ] {
            let owned = ingress.advance(plain, cursor());
            assert_eq!(owned.terminal_bytes, plain);
            assert!(owned.events.is_empty());
            let segments = ingress.advance_segments(plain, cursor);
            assert!(
                matches!(&segments[..], [TerminalGraphicsSegment::Terminal(std::borrow::Cow::Borrowed(bytes))] if *bytes == plain),
                "ordinary terminal output should not allocate a copy"
            );
        }

        let mixed = b"head\x1b]2;title\x07\x1b[1;32mgreen\x1b[0m\x1bP$qm\x1b\\tail";
        let mut pos = 0;
        ingress.advance_ordered(mixed, |segment| {
            let TerminalGraphicsSegment::Terminal(std::borrow::Cow::Borrowed(slice)) = segment else {
                panic!("pass-through text and controls should borrow the original slice");
            };
            assert!(std::ptr::eq(slice, &mixed[pos..pos + slice.len()]));
            pos += slice.len();
        }, cursor);
        assert_eq!(pos, mixed.len());

        assert!(
            ingress
                .advance_segments(b"\x1b_Ga=q,i=7,f=24,s=1,v=1;", cursor)
                .is_empty()
        );
        assert!(ingress.advance_segments(b"AAAA", cursor).is_empty());
        let segments = ingress.advance_segments(b"\x1b\\tail", cursor);
        assert!(
            matches!(&segments[..], [TerminalGraphicsSegment::Event(TerminalGraphicsEvent::Respond(_)), TerminalGraphicsSegment::Terminal(bytes)] if bytes.as_ref() == b"tail")
        );

        // The complete-frame probe and the streaming route must both stop
        // at cancellation or a new ESC, without issuing a Kitty response.
        for cancel in [&b"\x18"[..], b"\x1a", b"\x1b[0m"] {
            let wire = [b"\x1b_Ga=q,i=7,f=24,s=1,v=1;AAAA".as_slice(), cancel, b"tail"].concat();
            let expected = if cancel.len() == 1 { &b"tail"[..] } else { b"\x1b[0mtail" };
            for cut in 0..=wire.len() {
                let mut output = Vec::new();
                for chunk in [&wire[..cut], &wire[cut..]] {
                    let result = ingress.advance(chunk, cursor());
                    assert!(result.events.is_empty(), "cut {cut}");
                    output.extend(result.terminal_bytes);
                }
                assert_eq!(output, expected, "cut {cut}");
            }
        }
    }

    #[test]
    fn ordered_advance_preserves_terminal_and_graphics_sequence() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let payload = BASE64.encode([0, 255, 0, 255]);
        let sequence = format!("before\x1b_Ga=T,f=32,s=1,v=1,i=42,C=1;{payload}\x1b\\after");
        let mut seen = Vec::new();

        ingress.advance_ordered(
            sequence.as_bytes(),
            |segment| match segment {
                TerminalGraphicsSegment::Terminal(bytes) => {
                    seen.push(format!(
                        "terminal:{}",
                        String::from_utf8(bytes.into_owned()).unwrap()
                    ));
                }
                TerminalGraphicsSegment::Event(TerminalGraphicsEvent::ImageReady(image)) => {
                    assert_eq!(image.id, TerminalImageId(42));
                    assert_eq!(image.protocol, TerminalImageProtocol::Kitty);
                    assert_eq!((image.width, image.height), (1, 1));
                    assert_eq!(image.rgba.as_ref(), &[0, 255, 0, 255]);
                    seen.push("image".to_string());
                }
                TerminalGraphicsSegment::Event(TerminalGraphicsEvent::Place(placement)) => {
                    assert_eq!(placement.id, TerminalImageId(42));
                    seen.push("place".to_string());
                }
                TerminalGraphicsSegment::Event(_) => {}
            },
            cursor,
        );

        assert_eq!(
            seen,
            ["terminal:before", "image", "place", "terminal:after"]
        );
    }

    #[test]
    fn ordered_plain_and_csi_output_does_not_query_graphics_cursor() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let cursor_calls = std::cell::Cell::new(0);
        let chunks: [&[u8]; 2] = [b"before\x1b", b"[31mcolored\x1b[0mafter"];
        let mut terminal_bytes = Vec::new();

        for chunk in chunks {
            ingress.advance_ordered(
                chunk,
                |segment| match segment {
                    TerminalGraphicsSegment::Terminal(bytes) => {
                        terminal_bytes.extend_from_slice(&bytes);
                    }
                    TerminalGraphicsSegment::Event(_) => panic!("unexpected graphics event"),
                },
                || {
                    cursor_calls.set(cursor_calls.get() + 1);
                    cursor()
                },
            );
        }

        assert_eq!(terminal_bytes, b"before\x1b[31mcolored\x1b[0mafter");
        assert_eq!(cursor_calls.get(), 0);
    }

    #[test]
    fn split_osc_sequence_is_consumed() {
        let payload = BASE64.encode(one_pixel_png());
        let seq = format!("\x1b]1337;File=inline=1:{payload}\x07");
        let first = ingress_advance_chunks(seq.as_bytes());
        assert!(first.terminal_bytes.contains(&b' '));
        assert!(first.events.iter().any(|event| {
            matches!(
                event,
                TerminalGraphicsEvent::ImageReady(image)
                    if image.protocol == TerminalImageProtocol::Iterm2
                        && image.width == 1
                        && image.height == 1
                        && image.rgba.as_ref() == &[255, 0, 0, 255]
            )
        }));
    }

    #[test]
    fn osc1337_multipart_preserves_pixels_and_only_places_inline_files() {
        let payload = BASE64.encode(one_pixel_png());
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        for flags in ["", "inline=0"] {
            let packet = format!("\x1b]1337;File={flags}:{payload}\x07");
            let result = ingress.advance(packet.as_bytes(), cursor());
            assert!(result.events.is_empty() && result.terminal_bytes.is_empty());
        }
        let (a, b) = payload.split_at(7);
        let packet = format!(
            "\x1b]1337;MultipartFile=inline=1;width=2;height=3;doNotMoveCursor=1\x07\x1b]1337;FilePart={a}\x07\x1b]1337;FilePart={b}\x1b\\"
        );
        for byte in packet.as_bytes().chunks(1) {
            assert!(ingress.advance(byte, cursor()).events.is_empty());
        }
        let result = ingress.advance(b"\x1b]1337;FileEnd\x07", cursor());
        assert!(result.terminal_bytes.is_empty());
        assert!(
            result
                .events
                .iter()
                .any(|e| matches!(e, TerminalGraphicsEvent::ImageReady(i)
            if i.rgba.as_ref() == [255,0,0,255] && (i.width,i.height)==(1,1)))
        );
        assert!(
            result
                .events
                .iter()
                .any(|e| matches!(e,TerminalGraphicsEvent::Place(p)
            if (p.cols,p.rows,p.pixel_width,p.pixel_height)==(2,1,20,20)))
        );
        ingress.advance(packet.as_bytes(), cursor());
        ingress.reset_stream();
        assert!(
            ingress
                .advance(b"\x1b]1337;FileEnd\x07", cursor())
                .events
                .is_empty()
        );
    }

    #[test]
    fn osc_payload_batches_preserve_opaque_bytes_and_split_terminators() {
        // CAN and SUB abort the frame instead of becoming title bytes.
        for cancel in [0x18, 0x1a] {
            let mut wire = b"before\x1b]2;cancel".to_vec();
            wire.push(cancel);
            wire.extend_from_slice(b"after\x1b]2;ok\x1b\\");
            for split in 0..=wire.len() {
                let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
                let mut output = ingress.advance(&wire[..split], cursor()).terminal_bytes;
                output.extend(ingress.advance(&wire[split..], cursor()).terminal_bytes);
                assert_eq!(output, b"beforeafter\x1b]2;ok\x1b\\", "cancel={cancel}, split={split}");
            }
        }
        let payload: Vec<_> = (0..=255)
            .filter(|byte| !matches!(byte, 0x07 | 0x18 | 0x1a | 0x1b))
            .collect();
        for terminator in [b"\x07".as_slice(), b"\x1b\\"] {
            let mut input = b"before\x1b]2;".to_vec();
            input.extend_from_slice(&payload);
            input.extend_from_slice(terminator);
            input.extend_from_slice(b"after\x1b[31mred\x1b[0m");
            let mut expected = b"before\x1b]2;".to_vec();
            expected.extend_from_slice(&payload);
            expected.extend_from_slice(terminator);
            expected.extend_from_slice(b"after\x1b[31mred\x1b[0m");
            for split in 0..=input.len() {
                let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
                let mut terminal = Vec::new();
                for chunk in [&input[..split], &input[split..]] {
                    ingress.advance_ordered(chunk, |segment| match segment {
                        TerminalGraphicsSegment::Terminal(bytes) => terminal.extend_from_slice(&bytes),
                        TerminalGraphicsSegment::Event(event) => panic!("unexpected event: {event:?}"),
                    }, cursor);
                }
                assert_eq!(terminal, expected, "split={split}, terminator={terminator:?}");
            }
        }
    }

    #[test]
    fn osc_payload_batch_keeps_the_encoded_limit_and_recovers_after_discard() {
        let limit = encoded_storage_limit();
        let mut data = Zeroizing::new(Vec::with_capacity(limit + 2));
        data.extend_from_slice(b"\x1b]");
        data.resize(2 + limit - 3, b'x');
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        ingress.state = ParserState::Osc(data);
        let result = ingress.advance(b"XXY\x07after", cursor());
        assert_eq!(result.terminal_bytes, b"after");
        assert!(matches!(result.events.as_slice(), [TerminalGraphicsEvent::Error(message)]
            if message == &GraphicsError::StorageLimitExceeded.to_string()));
        assert_eq!(ingress.advance(b"\x1b]2;ok\x07", cursor()).terminal_bytes, b"\x1b]2;ok\x07");
    }

    #[test]
    fn gif_payload_preserves_animation_frames() {
        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut bytes);
            encoder
                .encode_frames([
                    Frame::from_parts(
                        RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255])),
                        0,
                        0,
                        Delay::from_numer_denom_ms(50, 1),
                    ),
                    Frame::from_parts(
                        RgbaImage::from_pixel(1, 1, image::Rgba([0, 255, 0, 255])),
                        0,
                        0,
                        Delay::from_numer_denom_ms(80, 1),
                    ),
                ])
                .unwrap();
        }
        let payload = BASE64.encode(bytes);
        let seq = format!("\x1b]1337;File=inline=1:{payload}\x07");
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());

        let result = ingress.advance(seq.as_bytes(), cursor());
        let image = result
            .events
            .iter()
            .find_map(|event| match event {
                TerminalGraphicsEvent::ImageReady(image) => Some(image),
                _ => None,
            })
            .expect("gif image event");

        assert_eq!(image.frames.len(), 2);
        assert_eq!(image.frames[0].delay_ms_numerator, 50);
        assert_eq!(image.frames[1].delay_ms_numerator, 80);
        assert!(Arc::ptr_eq(&image.rgba, &image.frames[0].rgba));
    }

    #[test]
    fn decoded_image_limits_cover_headers_and_accumulated_gif_frames() {
        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut bytes);
            encoder
                .encode_frames((0..2).map(|_| {
                    Frame::new(RgbaImage::from_pixel(
                        512,
                        512,
                        image::Rgba([255, 0, 0, 255]),
                    ))
                }))
                .unwrap();
        }
        assert!(matches!(
            decode_image_bytes(&bytes, DEFAULT_PIXEL_LIMIT, 1),
            Err(GraphicsError::StorageLimitExceeded)
        ));
        assert!(matches!(
            decode_image_bytes(&bytes, 512, 16),
            Err(GraphicsError::PixelLimitExceeded)
        ));
        let decoded = decode_image_bytes(&bytes, DEFAULT_PIXEL_LIMIT, 2).unwrap();
        assert_eq!(
            decoded.frames[1].rgba.as_ref(),
            vec![255, 0, 0, 255].repeat(512 * 512)
        );
    }

    #[test]
    fn invalid_iterm2_base64_does_not_leak_escape_sequence() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let result = ingress.advance(b"\x1b]1337;File=inline=1:not base64\x07", cursor());

        assert!(result.terminal_bytes.is_empty());
        assert!(
            result
                .events
                .iter()
                .any(|event| matches!(event, TerminalGraphicsEvent::Error(_)))
        );
    }

    #[test]
    fn kitty_transmit_only_does_not_place_until_put_action() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let payload = BASE64.encode([0, 255, 0, 255]);
        let upload = format!("\x1b_Ga=t,f=32,s=1,v=1,i=42;{payload}\x1b\\");
        let uploaded = ingress.advance(upload.as_bytes(), cursor());

        assert!(uploaded.terminal_bytes.is_empty());
        assert!(uploaded.events.iter().any(|event| {
            matches!(
                event,
                TerminalGraphicsEvent::ImageReady(TerminalImageData {
                    id: TerminalImageId(42),
                    ..
                })
            )
        }));
        assert!(
            !uploaded
                .events
                .iter()
                .any(|event| matches!(event, TerminalGraphicsEvent::Place(_)))
        );

        let placed = ingress.advance(b"\x1b_Ga=p,i=42,c=3,r=2,z=4\x1b\\", cursor());
        assert!(placed.terminal_bytes.is_empty());
        assert!(
            placed
                .events
                .contains(&TerminalGraphicsEvent::MoveCursor { cols: 3, rows: 2 })
        );
        assert!(placed.events.iter().any(|event| {
            matches!(
                event,
                TerminalGraphicsEvent::Place(TerminalImagePlacement {
                    id: TerminalImageId(42),
                    cols: 3,
                    rows: 2,
                    z_index: 4,
                    ..
                })
            )
        }));
    }

    #[test]
    fn kitty_animation_frame_upload_and_control_update_image() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let base_payload = BASE64.encode([255, 0, 0, 255]);
        let upload = format!("\x1b_Ga=t,f=32,s=1,v=1,i=42;{base_payload}\x1b\\");
        ingress.advance(upload.as_bytes(), cursor());

        let frame_payload = BASE64.encode([0, 255, 0, 255]);
        let frame = format!("\x1b_Ga=f,f=32,s=1,v=1,i=42,z=80;{frame_payload}\x1b\\");
        let frame_result = ingress.advance(frame.as_bytes(), cursor());
        let updated = frame_result
            .events
            .iter()
            .find_map(|event| match event {
                TerminalGraphicsEvent::ImageUpdated(image) => Some(image),
                _ => None,
            })
            .expect("animation frame update");

        assert_eq!(updated.frames.len(), 2);
        assert!(updated.frames[0].gapless);
        assert_eq!(updated.frames[1].rgba.as_ref(), &[0, 255, 0, 255]);
        assert_eq!(updated.frames[1].delay_ms_numerator, 80);

        let control = ingress.advance(b"\x1b_Ga=a,i=42,s=3,v=2\x1b\\", cursor());
        let controlled = control
            .events
            .iter()
            .find_map(|event| match event {
                TerminalGraphicsEvent::ImageUpdated(image) => Some(image),
                _ => None,
            })
            .expect("animation control update");
        assert!(controlled.animation.running);
        assert!(!controlled.animation.loading);
        assert_eq!(controlled.animation.loop_limit, Some(1));

        // Replacing a frame must not change a snapshot still queued for display.
        let replacement = format!("\x1b_Ga=f,f=32,s=1,v=1,i=42,r=2;{base_payload}\x1b\\");
        ingress.advance(replacement.as_bytes(), cursor());
        assert_eq!(updated.frames[1].rgba.as_ref(), &[0, 255, 0, 255]);
        assert_eq!(
            ingress.kitty_images[&TerminalImageId(42)].frames[1]
                .rgba
                .as_ref(),
            &[255, 0, 0, 255]
        );
    }

    #[test]
    fn kitty_animation_composes_frame_rectangles() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let base_payload = BASE64.encode([255, 0, 0, 255, 0, 0, 255, 255]);
        let upload = format!("\x1b_Ga=t,f=32,s=2,v=1,i=51;{base_payload}\x1b\\");
        ingress.advance(upload.as_bytes(), cursor());

        let overlay_payload = BASE64.encode([0, 255, 0, 255]);
        let frame = format!("\x1b_Ga=f,f=32,s=1,v=1,i=51,x=1,y=0,c=1,X=1;{overlay_payload}\x1b\\");
        ingress.advance(frame.as_bytes(), cursor());

        let composed = ingress.advance(
            b"\x1b_Ga=c,i=51,r=2,c=1,x=0,y=0,X=0,Y=0,w=2,h=1,C=1\x1b\\",
            cursor(),
        );
        let image = composed
            .events
            .iter()
            .find_map(|event| match event {
                TerminalGraphicsEvent::ImageUpdated(image) => Some(image),
                _ => None,
            })
            .expect("composition update");

        assert_eq!(image.rgba.as_ref(), &[255, 0, 0, 255, 0, 255, 0, 255]);
    }

    #[test]
    fn kitty_yazi_kgp_old_upload_uses_no_cursor_movement() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let payload = BASE64.encode([0, 0, 0, 255, 255, 255]);
        let seq = format!("\x1b_Gq=2,a=T,z=-1,C=1,f=24,s=2,v=1,m=0;{payload}\x1b\\");
        let result = ingress.advance(seq.as_bytes(), cursor());

        assert!(result.terminal_bytes.is_empty());
        assert!(result.events.iter().any(|event| {
            matches!(
                event,
                TerminalGraphicsEvent::ImageReady(TerminalImageData {
                    width: 2,
                    height: 1,
                    protocol: TerminalImageProtocol::Kitty,
                    ..
                })
            )
        }));
        assert!(result.events.iter().any(|event| {
            matches!(
                event,
                TerminalGraphicsEvent::Place(TerminalImagePlacement {
                    row: 0,
                    col: 0,
                    cols: 1,
                    rows: 1,
                    z_index: -1,
                    ..
                })
            )
        }));
    }

    #[test]
    fn kitty_display_geometry_source_rect_and_z_index_are_preserved() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let payload = BASE64.encode([
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ]);
        let seq =
            format!("\x1b_Ga=T,f=32,s=2,v=2,i=77,x=1,y=0,w=1,h=2,c=4,r=2,z=-3;{payload}\x1b\\");
        let result = ingress.advance(seq.as_bytes(), cursor());

        assert!(result.terminal_bytes.is_empty());
        assert!(
            result
                .events
                .contains(&TerminalGraphicsEvent::MoveCursor { cols: 4, rows: 2 })
        );
        assert!(result.events.iter().any(|event| {
            matches!(
                event,
                TerminalGraphicsEvent::Place(TerminalImagePlacement {
                    id: TerminalImageId(77),
                    cols: 4,
                    rows: 2,
                    source_x: 1,
                    source_y: 0,
                    source_width: 1,
                    source_height: 2,
                    z_index: -3,
                    ..
                })
            )
        }));
    }

    #[test]
    fn kitty_yazi_kgp_old_chunked_upload_without_explicit_id_completes() {
        let raw = [0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 255, 0];
        let payload = BASE64.encode(raw);
        let split = payload.len() / 2;
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());

        let first = format!(
            "\x1b_Gq=2,a=T,z=-1,C=1,f=24,s=2,v=2,m=1;{}\x1b\\",
            &payload[..split]
        );
        let second = format!("\x1b_Gm=0;{}\x1b\\", &payload[split..]);

        assert!(
            ingress
                .advance(first.as_bytes(), cursor())
                .events
                .is_empty()
        );
        let result = ingress.advance(second.as_bytes(), cursor());

        assert!(result.events.iter().any(|event| {
            matches!(
                event,
                TerminalGraphicsEvent::ImageReady(TerminalImageData {
                    id: TerminalImageId(4294967296),
                    width: 2,
                    height: 2,
                    protocol: TerminalImageProtocol::Kitty,
                    ..
                })
            )
        }));
        assert!(result.events.iter().any(|event| {
            matches!(
                event,
                TerminalGraphicsEvent::Place(TerminalImagePlacement {
                    id: TerminalImageId(4294967296),
                    row: 0,
                    col: 0,
                    ..
                })
            )
        }));
    }

    #[test]
    fn kitty_yazi_kgp_old_delete_without_payload_clears_all_images() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        ingress.advance(
            b"\x1b_Ga=T,i=17,f=32,s=1,v=1,C=1,q=2;/wAA/w==\x1b\\",
            cursor(),
        );
        let result = ingress.advance(b"\x1b_Gq=2,a=d,d=A\x1b\\", cursor());

        assert_eq!(
            result.events,
            vec![
                TerminalGraphicsEvent::DeletePlacement { serial: 1 },
                TerminalGraphicsEvent::Delete {
                    id: Some(TerminalImageId(17))
                }
            ]
        );
        assert!(result.terminal_bytes.is_empty());
    }

    #[test]
    fn kitty_chunked_png_waits_until_final_chunk() {
        let payload = BASE64.encode(one_pixel_png());
        // Include splits inside every quartet and immediately after padding.
        for split in 0..=payload.len() {
            let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
            let first = format!("\x1b_Ga=T,f=100,i=7,m=1;{}\x1b\\", &payload[..split]);
            let second = format!("\x1b_Gm=0;{}\x1b\\", &payload[split..]);

            let first = ingress.advance(first.as_bytes(), cursor());
            assert!(first.events.is_empty());

            let second = ingress.advance(second.as_bytes(), cursor());
            assert!(second.events.iter().any(|event| {
                matches!(
                    event,
                    TerminalGraphicsEvent::ImageReady(image)
                        if image.id == TerminalImageId(7)
                            && image.width == 1
                            && image.height == 1
                            && image.rgba.as_ref() == &[255, 0, 0, 255]
                )
            }));
        }

        // Two separately valid encodings cannot be concatenated after padding.
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let first = ingress.advance(b"\x1b_Ga=T,f=32,s=1,v=1,i=7,m=1;/w==\x1b\\", cursor());
        assert!(first.events.is_empty());
        let last = ingress.advance(b"\x1b_Gm=0;AAD/\x1b\\", cursor());
        assert!(last.events.iter().any(|e| matches!(
            e, TerminalGraphicsEvent::Error(message) if message == &GraphicsError::InvalidBase64.to_string()
        )));
        assert!(!last.events.iter().any(|e| matches!(e, TerminalGraphicsEvent::ImageReady(_))));
    }

    #[test]
    fn kitty_file_transmission_cannot_access_local_paths() {
        let outside = tempfile::tempdir().unwrap();
        let path = outside.path().join("tty-graphics-protocol-图片.png");
        let bytes = one_pixel_png();
        std::fs::write(&path, &bytes).unwrap();

        let payload = BASE64.encode(path.to_string_lossy().as_bytes());
        for transmission in ["f", "t"] {
            let options = GraphicsOptions::default();
            let control = options.kitty_file_transmission.clone();
            let mut ingress = GraphicsIngress::new(options);
            let sequence = format!("\x1b_Ga=T,t={transmission},f=100,i=12;{payload}\x1b\\");
            let result = ingress.advance(sequence.as_bytes(), cursor());

            assert!(result.events.iter().any(|event| {
                matches!(
                    event,
                    TerminalGraphicsEvent::Error(message)
                        if message == "Kitty local file transmission is disabled"
                )
            }));
            assert!(control.pending_authorization_prompt().is_some());
            assert!(path.exists());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn kitty_authorized_files_preserve_pixels_and_clean_only_marked_temporaries() {
        let options = GraphicsOptions::default();
        let control = options.kitty_file_transmission.clone();
        assert!(control.authorization_prompt().unwrap().resolve(true).unwrap());
        let directory = tempfile::tempdir().unwrap();
        let mut ingress = GraphicsIngress::new(options);
        for (mode, name, retained) in [
            ("f", "图片.png", true),
            ("t", "ordinary.png", true),
            ("t", "tty-graphics-protocol-图片.png", false),
        ] {
            let path = directory.path().join(name);
            fs::write(&path, one_pixel_png()).unwrap();
            let result = kitty_file_advance(&mut ingress, mode, &path);
            let image = result
                .events
                .iter()
                .find_map(|event| match event {
                    TerminalGraphicsEvent::ImageReady(image) => Some(image),
                    _ => None,
                })
                .expect("authorized file image");
            assert_eq!(image.rgba.as_ref(), &[255, 0, 0, 255], "{mode}: {name}");
            assert_eq!(path.exists(), retained, "{mode}: {name}");
        }
        let inaccessible = [
            directory.path().join("missing"),
            directory.path().to_owned(),
        ];
        for path in inaccessible {
            let result = kitty_file_advance(&mut ingress, "f", &path);
            assert!(result.events.contains(&TerminalGraphicsEvent::Respond(
                b"\x1b_Gi=12;EBADF:Failed to read image file\x1b\\".to_vec()
            )));
        }
        ingress.reset_stream();
        let denied = kitty_file_advance(&mut ingress, "f", &directory.path().join("图片.png"));
        assert!(denied.events.contains(&TerminalGraphicsEvent::Respond(
            b"\x1b_Gi=12;EBADF:Failed to read image file\x1b\\".to_vec()
        )));
        assert!(control.pending_authorization_prompt().unwrap().resolve(false).unwrap());
        let denied = kitty_file_advance(&mut ingress, "f", &directory.path().join("图片.png"));
        assert!(denied.events.contains(&TerminalGraphicsEvent::Respond(
            b"\x1b_Gi=12;EBADF:Failed to read image file\x1b\\".to_vec()
        )));
        assert!(control.pending_authorization_prompt().is_none());
        assert!(control.authorization_prompt().unwrap().resolve(true).unwrap());
        let granted = kitty_file_advance(&mut ingress, "f", &directory.path().join("图片.png"));
        assert!(granted.events.contains(&TerminalGraphicsEvent::Respond(
            b"\x1b_Gi=12;OK\x1b\\".to_vec()
        )));
        assert!(!format!("{control:?}").contains(&directory.path().to_string_lossy().into_owned()));
    }

    #[cfg(unix)]
    #[test]
    fn kitty_file_transmission_rejects_unreadable_files() {
        use std::os::unix::fs::PermissionsExt;

        let options = GraphicsOptions::default();
        let control = options.kitty_file_transmission.clone();
        assert!(control.authorization_prompt().unwrap().resolve(true).unwrap());
        let directory = tempfile::tempdir().unwrap();
        let path = directory
            .path()
            .join("tty-graphics-protocol-unreadable.png");
        std::fs::write(&path, one_pixel_png()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();

        let mut ingress = GraphicsIngress::new(options);
        let result = kitty_file_advance(&mut ingress, "f", &path);

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(result.events.iter().any(|event| {
            matches!(
                event,
                TerminalGraphicsEvent::Error(message)
                    if message
                        == "Kitty local file transmission could not read the approved file"
            )
        }));
    }

    #[test]
    fn synchronized_output_releases_on_deadline_or_limit_and_resets_with_stream() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let pending = ingress.advance(b"\x1b[?2026hpartial", cursor());
        assert_eq!(pending, GraphicsAdvance::default());
        ingress.sync_deadline = Some(web_time::Instant::now());
        assert_eq!(ingress.advance(b"", cursor()).terminal_bytes, b"partial");
        let mut oversized = b"\x1b[?2026h".to_vec();
        oversized.extend(std::iter::repeat_n(b'x', SYNC_LIMIT + 5));
        assert_eq!(
            ingress.advance(&oversized, cursor()).terminal_bytes,
            vec![b'x'; SYNC_LIMIT + 5]
        );
        ingress.advance(b"\x1b[?2026hdiscard", cursor());
        ingress.reset_stream();
        assert_eq!(
            ingress.advance(b"new shell", cursor()).terminal_bytes,
            b"new shell"
        );
        assert_eq!(ingress.sync_deadline(), None);

        let frame = b"\x1b[?2026hA\x1b[?2026hB\x1b[?2026X\x1b[?2026ltail";
        for split in 0..=frame.len() {
            let mut seen = Vec::new();
            for part in [&frame[..split], &frame[split..]] {
                ingress.advance_ordered(part, |segment| match segment {
                    TerminalGraphicsSegment::Terminal(std::borrow::Cow::Borrowed(bytes)) => {
                        seen.extend_from_slice(bytes);
                    }
                    _ => panic!("expected borrowed text during replay"),
                }, cursor);
            }
            assert_eq!(seen, b"AB\x1b[?2026Xtail", "split {split}");
            assert_eq!(ingress.sync_deadline(), None);
        }
    }

    #[test]
    fn kitty_soft_delete_keeps_uploaded_pixels_for_replacement() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let payload = BASE64.encode([0, 255, 0, 255]);
        ingress.advance(
            format!("\x1b_Ga=T,f=32,s=1,v=1,i=42;{payload}\x1b\\").as_bytes(),
            cursor(),
        );
        ingress.advance(b"\x1b_Ga=d,d=a,q=2\x1b\\", cursor());
        let placed = ingress.advance(b"\x1b_Ga=p,i=42,C=1,q=2\x1b\\", cursor());
        assert!(
            matches!(placed.events.as_slice(), [TerminalGraphicsEvent::Place(placement)] if placement.id == TerminalImageId(42))
        );
        ingress.advance(b"\x1b_Ga=d,d=I,i=42\x1b\\", cursor());
        let missing = ingress.advance(b"\x1b_Ga=p,i=42,C=1\x1b\\", cursor());
        assert!(missing.events.contains(&TerminalGraphicsEvent::Respond(
            b"\x1b_Gi=42;ENOENT:Image or placement not found\x1b\\".to_vec()
        )));
    }

    #[test]
    fn kitty_delete_and_query_emit_control_events() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());

        let delete = ingress.advance(b"\x1b_Ga=d,d=i,i=9;\x1b\\", cursor());
        assert_eq!(
            delete.events,
            vec![TerminalGraphicsEvent::Respond(
                b"\x1b_Gi=9;OK\x1b\\".to_vec()
            )]
        );

        let query = ingress.advance(b"\x1b_Ga=q,i=9,f=24,s=1,v=1;AAAA\x1b\\", cursor());
        assert_eq!(
            query.events,
            vec![TerminalGraphicsEvent::Respond(
                b"\x1b_Gi=9;OK\x1b\\".to_vec()
            )]
        );
    }

    #[test]
    fn sixel_sequence_is_decoded() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let result = ingress.advance(b"\x1bPq#0;2;100;0;0#0~-\x1b\\", cursor());

        assert!(result.terminal_bytes.is_empty());
        let image = result
            .events
            .iter()
            .find_map(|event| match event {
                TerminalGraphicsEvent::ImageReady(image) => Some(image),
                _ => None,
            })
            .unwrap();
        assert_eq!((image.width, image.height), (1, 6));
        assert_eq!(image.rgba.as_ref(), [255, 0, 0, 255].repeat(6));
        assert!(
            result
                .events
                .contains(&TerminalGraphicsEvent::SixelCursor { rows: 0, column: 0 })
        );
    }

    #[test]
    fn sixel_c1_cancel_and_utf8_are_packet_independent() {
        for sequence in [
            b"\x90q#1;2;100;0;0~\x9c".as_slice(),
            b"\x1bPq#1;2;100;0;0~\x1b\\",
        ] {
            for split in 0..=sequence.len() {
                let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
                let first = ingress.advance(&sequence[..split], cursor());
                let second = ingress.advance(&sequence[split..], cursor());
                assert!(first.terminal_bytes.is_empty() && second.terminal_bytes.is_empty());
                let events = first
                    .events
                    .into_iter()
                    .chain(second.events)
                    .collect::<Vec<_>>();
                let image = events
                    .iter()
                    .find_map(|event| match event {
                        TerminalGraphicsEvent::ImageReady(image) => Some(image),
                        _ => None,
                    })
                    .unwrap();
                assert_eq!(image.rgba.as_ref(), [255, 0, 0, 255].repeat(6));
            }
        }
        for input in [
            b"\x1bPq~\x18text".as_slice(),
            b"\x1bPq~\x1atext",
            b"\x1bPq~\x1b[2Jtext",
        ] {
            let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
            let result = ingress.advance(input, cursor());
            assert!(result.events.is_empty());
            assert_eq!(
                result.terminal_bytes,
                if input.contains(&0x18) || input.contains(&0x1a) {
                    b"text".as_slice()
                } else {
                    b"\x1b[2Jtext"
                }
            );
        }
        // Exercise the display context as well as the standalone graphics
        // consumer. Neither a cancelled upload nor a bad prefix owns "OK".
        for bytes in [
            b"\x90q~\xe0\x9cOK".as_slice(),
            b"\x90q~\xe2\x9cOK",
            b"\x90q~\xe2\x9c\x93hidden\x9cOK",
            b"\x90q~\xf0\x9c\x80\x80hidden\x9cOK",
            b"\x90q~\xf4\x9cOK",
            b"\x90q~\xc3\x9chidden\x9cOK",
            b"\x1bPq~\x1aOK",
            b"\x1b_Gf=24;abc\x1aOK",
        ] {
            for split in 0..=bytes.len() {
                let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
                let mut text = Vec::new();
                for part in [&bytes[..split], &bytes[split..]] {
                    ingress.advance_after_probe(
                        part,
                        &mut |segment, _| {
                            if let TerminalGraphicsSegment::Terminal(data) = segment {
                                text.extend_from_slice(&data);
                            }
                        },
                        || GraphicsContext { substitute: true, ..cursor().into() },
                    );
                }
                assert_eq!(text, b"OK", "split {split} of {bytes:?}");
            }
        }
        let text = "А\u{410}中\u{10eeee}".as_bytes();
        for split in 0..=text.len() {
            let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
            let first = ingress.advance(&text[..split], cursor());
            let second = ingress.advance(&text[split..], cursor());
            assert!(first.events.is_empty() && second.events.is_empty());
            assert_eq!([first.terminal_bytes, second.terminal_bytes].concat(), text);
        }
    }

    #[test]
    fn vim_dcs_queries_are_not_decoded_as_sixel_images() {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let sequence = b"\x1bP$qm\x1b\\\x1bP+q544e\x1b\\";
        let chunks = [
            &sequence[..3],
            &sequence[3..7],
            &sequence[7..13],
            &sequence[13..],
        ];
        let mut terminal_bytes = Vec::new();
        let mut events = Vec::new();

        // PTY reads can split a DCS at any byte, including its prefix and terminator.
        for chunk in chunks {
            let result = ingress.advance(chunk, cursor());
            terminal_bytes.extend(result.terminal_bytes);
            events.extend(result.events);
        }

        assert_eq!(terminal_bytes, sequence);
        assert!(events.is_empty());
    }

    #[test]
    fn sixel_numeric_raster_parameters_remain_supported() {
        assert!(looks_like_sixel(b"q#0~"));
        assert!(looks_like_sixel(b"0;1;0q#0~"));
        assert!(!looks_like_sixel(b"$qm"));
        assert!(!looks_like_sixel(b"+q544e"));
    }

    #[test]
    fn eight_bit_c1_graphics_starters_pass_through_to_terminal_parser() {
        let payload = BASE64.encode(one_pixel_png());
        let mut seq = b"\x9d1337;File=inline=1:".to_vec();
        seq.extend_from_slice(payload.as_bytes());
        seq.push(0x9c);
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let result = ingress.advance(&seq, cursor());

        assert_eq!(result.terminal_bytes, seq);
        assert!(result.events.is_empty());
    }

    fn ingress_advance_chunks(bytes: &[u8]) -> GraphicsAdvance {
        let mut ingress = GraphicsIngress::new(GraphicsOptions::default());
        let mid = bytes.len() / 2;
        let mut first = ingress.advance(&bytes[..mid], cursor());
        let second = ingress.advance(&bytes[mid..], cursor());
        first.terminal_bytes.extend(second.terminal_bytes);
        first.events.extend(second.events);
        first
    }

    fn one_pixel_png() -> Vec<u8> {
        let mut png = RgbaImage::new(1, 1);
        png.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(png)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    }

    fn kitty_file_advance(
        ingress: &mut GraphicsIngress,
        transmission: &str,
        path: &Path,
    ) -> GraphicsAdvance {
        let payload = BASE64.encode(path.to_string_lossy().as_bytes());
        let sequence = format!("\x1b_Ga=T,t={transmission},f=100,i=12;{payload}\x1b\\");
        ingress.advance(sequence.as_bytes(), cursor())
    }
}

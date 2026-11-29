    // PalmVI regression fixture for an isolated Azter checkout's GameInput tests.
    #[test]
    fn palmvi_startup_topology() {
        let only = std::env::var("PALMVI_TEST_TOPOLOGY").unwrap() == "only";
        for merged in [true, false] {
            let (hub, source) = fake_with(merged);
            let pads = Log::default();
            register(hub, GAMEPAD_KIND, 2, &pads);
            assert_eq!(pads.lock().unwrap().is_empty(), only);
            let keys = Log::default();
            register(hub, KEYBOARD_KIND, 2, &keys);
            assert_eq!(keys.lock().unwrap().len(), 1);
            let mice = Log::default();
            register(hub, MOUSE_KIND, 2, &mice);
            let sample=MouseState{position_x: 31, position_y: -17, buttons: 3, ..Default::default()};
            {
                let mut source=source.lock().unwrap();
                source.mouse=Some(sample);
                source.keys=vec![key(b'W')];
                source.pads[0]=Some(PadState{buttons:A,..Default::default()});
            }
            hub.poll();
            assert_eq!(mice.lock().unwrap().len(),1);
            let reading = current(hub, MOUSE_KIND, MOUSE).unwrap();
            let mut out=MouseState::default();
            assert!(mouse_state(reading,&mut out));
            assert_eq!(out,sample);
            release(reading);
            let reading = current(hub,KEYBOARD_KIND,KEYBOARD).unwrap();
            assert!(super::reading(reading).value == Value::Keys(vec![key(b'W')]));
            release(reading);
            let device = if merged {FALLBACK} else {0};
            let mut found=std::ptr::null();
            let hr=find_by_id(&hub.object,&hub.devices[device].info.id,&mut found);
            if only {
                assert_eq!(hr,DEVICE_NOT_FOUND);
                assert!(found.is_null() && pads.lock().unwrap().is_empty());
                assert_eq!(current(hub,GAMEPAD_KIND,device),Err(DEVICE_DISCONNECTED));
            } else {
                assert_eq!(hr,S_OK);
                let reading=current(hub,GAMEPAD_KIND,device).unwrap();
                assert_eq!(pad(reading).buttons & A, A);
                release(reading);
            }
        }
    }

//! A sideways current carries a forward throw into a retaining wall. Watch
//! both the pairing and the unmodified double-precision motion frames.
use super::*;
use bcore_worldgen::block_predicate::catalog;

fn channel(v: ProtocolVersion, fluid: &str) -> Fixture {
    let start = z(v).floor() as i32;
    let liquid = catalog().definition(fluid).unwrap();
    Fixture::with_layout(v, |key, column| {
        for x in 6..=10 {
            for bz in start + 1..=start + 6 {
                if key != (0, bz.div_euclid(16)) {
                    continue;
                }
                let id = if x == 10 || bz == start + 6 {
                    STONE
                } else {
                    liquid
                        .with_property(liquid.default_state, "level", &(x - 6).to_string())
                        .unwrap()
                };
                assert!(column.set(x, 65, bz.rem_euclid(16) as usize, id));
            }
        }
    })
}

fn reach(c: &mut Client, id: i32, x: f64) -> [f64; 6] {
    let prefix = ints(&[id]);
    let decode = |p: &[u8]| -> Option<[f64; 6]> {
        let row = p.strip_prefix(prefix.as_slice())?;
        assert_eq!(row.len(), 61);
        let coords =
            std::array::from_fn(|i| f64::from_be_bytes(row[8 * i..8 * i + 8].try_into().unwrap()));
        (coords[0] >= x).then_some(coords)
    };
    wait(c, Wire::PlayTeleportEntity, |p| decode(p).is_some());
    frames(&c.seen, Wire::PlayTeleportEntity.id(c.version))
        .find_map(decode)
        .unwrap()
}

#[test]
fn item_flow_reaches_both_viewers_then_resumes_and_allows_pickup() {
    for v in ProtocolVersion::ALL {
        for (fluid, stack) in [("water", "bread"), ("lava", "netherite_ingot")] {
            let fixture = channel(v, fluid);
            let columns = fixture.bytes();
            let live = fixture.live();
            let mut a = Client::join_version(live.address, "Builder", 1, true, v);
            let mut b = Client::join_version(live.address, "Viewer", 2, true, v);
            b.mode(3);
            let item = damage::throw(&mut a, 6.5, 21., stack);
            let halfway = reach(&mut a, item.id, 7.25);
            assert!(halfway[3] > 0.02, "{v:?} {fluid} {halfway:?}");
            assert_eq!(reach(&mut b, item.id, 7.25), halfway);
            assert_eq!(only_spawn(&b), item);
            live.stop();
            drop((a, b));
            let next = fixture.live();
            let mut c = Client::join_version(next.address, "Builder", 3, true, v);
            wait(&mut c, Wire::PlayAddEntity, |_| true);
            let restored = only_spawn(&c);
            assert_eq!(restored.uuid, item.uuid);
            assert!(restored.pos[0] >= halfway[0]);
            let end = reach(&mut c, restored.id, 9.875);
            assert_eq!(end[0], 9.875);
            assert!((65.0..66.0).contains(&end[1]));
            c.command("effect give @s fire_resistance infinite 0 true");
            c.move_to(9.5, 65., end[2]);
            wait(&mut c, Wire::PlayTakeItemEntity, |p| {
                p == ints(&[restored.id, 392, 3])
            });
            assert_eq!(
                snapshot(&mut c, "@s")["Inventory"],
                json!([{"Slot":0,"id":format!("minecraft:{stack}"),"count":3}])
            );
            next.stop();
            assert!(fixture.bytes() == columns);
        }
    }
}

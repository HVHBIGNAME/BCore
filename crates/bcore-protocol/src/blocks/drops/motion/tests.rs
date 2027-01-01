use super::*;
use crate::blocks::drops::native::{floor, item, oracle, VERSIONS};
use serde_json::Value;

#[test]
fn item_flow_follows_both_native_impulses_on_every_level_tick() {
    use crate::blocks::drops::native::item_for;
    for v in VERSIONS {
        let paths = flow::tests::capture(v)["paths"].as_array().unwrap();
        assert_eq!(paths.len(), 50);
        let mut ticks = 0;
        for path in paths {
            let block = flow::tests::terrain(v, &path["cells"]);
            let mut drop = item_for(v, "netherite_ingot", 3);
            let [x, y, z]: [f64; 3] = serde_json::from_value(path["position"].clone()).unwrap();
            drop.entity.position = Position { x, y, z };
            drop.entity.age = 7;
            drop.entity.id = 513;
            drop.grounded = path["grounded"].as_bool().unwrap();
            drop.motion = serde_json::from_value(path["motion"].clone()).unwrap();
            for (n, row) in path["ticks"].as_array().unwrap().iter().enumerate() {
                let case = format!("{v:?} {} tick {}", path["name"], n + 1);
                let search = drop.advance(v, &block);
                drop.entity.age += 1;
                let actual = pose(&drop);
                check(&actual[..3], row[0].as_array().unwrap(), &case);
                check(&actual[3..], row[1].as_array().unwrap(), &case);
                assert_eq!(row[2], drop.grounded, "{case}");
                check(&[drop.fall], &row.as_array().unwrap()[3..4], &case);
                assert_eq!(row[4], u8::from(search), "{case}");
                assert!(drop.alive(), "{case}");
                ticks += 1;
            }
        }
        assert_eq!(ticks, 694);
    }
}

fn check(actual: &[f64], expected: &[Value], case: &str) {
    assert_eq!(actual.len(), expected.len());
    for (&a, b) in actual.iter().zip(expected) {
        assert!(
            (a - b.as_f64().unwrap()).abs() <= 1.0e-12,
            "{case}: {actual:?} != {expected:?}"
        );
    }
}

fn pose(drop: &Drop) -> [f64; 6] {
    let Position { x, y, z } = drop.entity.position;
    let [vx, vy, vz] = drop.motion;
    [x, y, z, vx, vy, vz]
}

#[test]
fn every_surface_uses_the_coefficients_of_its_native_block() {
    let data = oracle();
    let rules = &data["rules"];
    for (version, registry) in VERSIONS
        .into_iter()
        .zip([bcore_registry::vanilla(), bcore_registry::vanilla_26_3()])
    {
        let bounce = &data[version.minecraft()]["bounce"];
        for state in &registry.states {
            let id = if version == VERSIONS[0] {
                state.id
            } else {
                bcore_registry::remap_26_3_state_to_worldgen(state.id).unwrap()
            };
            let surface = collision::cell(version, id).unwrap().item_surface;
            let name = &state.name;
            assert_eq!(
                surface.friction(),
                rules["friction_exceptions"][name].as_f64().unwrap_or(0.6) as f32,
                "{name}"
            );
            assert_eq!(
                surface.speed() as f32,
                rules["speed_exceptions"][name].as_f64().unwrap_or(1.) as f32,
                "{name}"
            );
            assert_eq!(
                surface.bounce(),
                bounce[name].as_f64().unwrap_or(0.),
                "{name}"
            );
        }
    }
}

#[test]
fn complete_dry_trajectories_include_search_phase_and_fall_distance() {
    let paths = oracle()["rules"]["motion"].as_object().unwrap();
    assert_eq!(paths.len(), 11);
    for v in VERSIONS {
        for (name, rows) in paths {
            let mut drop = item("BREAD", 3);
            drop.entity.age = 7;
            drop.entity.id = 514;
            let block = if let Some(id) = name.strip_prefix("rest_") {
                drop.entity.id = id.parse().unwrap();
                drop.entity.position.y = 65.;
                drop.motion = [0.; 3];
                drop.grounded = true;
                floor("STONE")
            } else {
                floor(name)
            };
            let rows = rows.as_array().unwrap();
            assert_eq!(rows.len(), 90);
            for (i, row) in rows.iter().enumerate() {
                let row = row.as_array().unwrap();
                let case = format!("{v:?} {name} tick {}", i + 1);
                let search = drop.advance(v, block);
                drop.entity.age += 1;
                check(&pose(&drop), &row[..6], &case);
                assert_eq!(row[6], drop.grounded, "{case}");
                assert_eq!(row[7], drop.entity.age, "{case}");
                assert_eq!(row[8], drop.delay, "{case}");
                assert_eq!(row[9], u8::from(search), "{case}");
                check(&[drop.fall], &row[10..11], &case);
                assert_eq!(row[11], 0, "{case}");
            }
        }
    }
}

#[test]
fn partial_impacts_and_exact_gravity_threshold_follow_each_version() {
    for v in VERSIONS {
        let rows = oracle()[v.minecraft()]["impacts"].as_array().unwrap();
        assert_eq!(rows.len(), 264);
        for row in rows {
            let name = row[0].as_str().unwrap();
            let speed = row[2].as_f64().unwrap();
            let mut drop = item("bread", 3);
            drop.entity.position = Position {
                x: 0.5,
                y: row[1].as_f64().unwrap() + speed * row[3].as_f64().unwrap(),
                z: 0.5,
            };
            drop.motion = [0.05, GRAVITY - speed, 0.];
            drop.advance(v, floor(name));
            check(
                &[drop.entity.position.y, drop.motion[0], drop.motion[1]],
                &row.as_array().unwrap()[4..7],
                &format!("{v:?} {row}"),
            );
            assert_eq!(row[7], drop.grounded);
        }
    }
}

#[test]
fn honey_and_soul_sand_slow_items_up_to_the_next_block_boundary() {
    let rows = oracle()["rules"]["speed_factors"].as_array().unwrap();
    assert_eq!(rows.len(), 18);
    for v in VERSIONS {
        for row in rows {
            let mut drop = item("bread", 2);
            drop.entity.position.y = row[1].as_f64().unwrap();
            drop.motion[1] = GRAVITY;
            drop.advance(v, floor(row[0].as_str().unwrap()));
            check(
                &drop.motion,
                &row.as_array().unwrap()[2..],
                &row.to_string(),
            );
        }
    }
}

#[test]
fn fluid_depth_threshold_and_motion_are_separate_from_the_camera_surface() {
    let data = &oracle()["rules"];
    assert_eq!(
        data["FLOAT_HEIGHT"].as_f64().unwrap() as f32,
        FLOAT_HEIGHT as f32
    );
    for (name, kind) in [("water", Fluid::Water), ("lava", Fluid::Lava)] {
        let impulses = data[name].as_array().unwrap();
        assert_eq!(impulses.len(), 7);
        for row in impulses {
            let actual = float([0.125, row[0].as_f64().unwrap(), -0.25], kind);
            check(&actual, &row.as_array().unwrap()[1..], name);
        }
    }
    let rows = data["depths"].as_array().unwrap();
    assert_eq!(rows.len(), 28);
    for v in VERSIONS {
        for row in rows {
            let mut drop = item("bread", 2);
            let name = row[0].as_str().unwrap();
            let block = floor(name);
            drop.entity.position.y = row[1].as_f64().unwrap();
            let depth = flow::sample(drop.body(), v, block).unwrap().depth;
            assert_eq!(
                depth[usize::from(name == "LAVA")],
                row[2].as_f64().unwrap(),
                "{row}"
            );
            drop.advance(v, block);
            check(
                &pose(&drop),
                &row.as_array().unwrap()[3..],
                &row.to_string(),
            );
        }
    }
}

#[test]
fn a_missing_column_defers_displacement_and_a_wall_only_stops_the_clipped_axis() {
    let mut drop = item("bread", 1);
    drop.entity.position.x = -0.2;
    drop.advance(VERSIONS[1], |p| (p.x < 0).then_some(0));
    assert_eq!(pose(&drop), [-0.2, 65.25, 2.5, 0.125, 0.2, -0.25]);
    drop.advance(VERSIONS[1], |p| Some(u32::from(p.x >= 0)));
    assert_eq!(drop.entity.position.x, -0.125);
    assert_eq!(drop.motion[0], 0.);
    assert_eq!(drop.entity.position.z, 2.25);
    assert!(drop.motion[1] > 0.);
    assert!(!drop.grounded);
}

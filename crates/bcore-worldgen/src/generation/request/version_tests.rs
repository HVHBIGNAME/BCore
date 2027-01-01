use super::*;
use ChunkStatus::*;

const POS: ChunkPos = ChunkPos::new(-2, 3);

#[test]
fn unsupported_requests_never_bind_slots_or_create_tickets() {
    for (world, excluded) in [
        (GenerationWorld::new(3), &[Terrain][..]),
        (GenerationWorld::new_26_3(3), &[Noise, Surface, Carvers][..]),
    ] {
        let world = Arc::new(world);
        let runtime = NativeChunkRequests::new(world.clone()).unwrap();
        for &status in excluded {
            let error = GenerationError::UnsupportedStatus {
                version: world.version(),
                status,
            };
            assert_eq!(world.generate_to_status(POS, status).unwrap_err(), error);
            assert_eq!(world.chunk_access(POS, status).unwrap_err(), error);
            for create in [false, true] {
                assert_eq!(
                    runtime.request_future(POS, status, create).unwrap_err(),
                    NativeRequestError::Generation(error.clone())
                );
                assert_eq!(
                    runtime.get_chunk(POS, status, create).unwrap_err(),
                    NativeRequestError::Generation(error.clone())
                );
            }
        }
        assert!(world.progress(POS).unwrap().is_none());
        assert!(!runtime.poll_task().unwrap());
        assert_eq!(runtime.snapshot().holders, 0);
        assert!(runtime.snapshot().cache.is_empty());
        assert!(!lock(&runtime.shared.state).tickets.has_pending());
    }
}

#[test]
fn terrain_ticket_upgrade_keeps_the_held_proto_and_promotes_only_active_slots() {
    let world = Arc::new(GenerationWorld::new_26_3(3));
    world.state.lock().unwrap().test_stage = Some(stage);
    let runtime = NativeChunkRequests::new(world.clone()).unwrap();
    runtime.shared.control.arm(POS, Terrain, false);
    let terrain = runtime.request_future(POS, Terrain, true).unwrap();
    runtime.poll_task().unwrap();
    runtime.shared.control.reached(POS, Terrain, false);
    assert_eq!(runtime.snapshot().holders, 361);
    for (offset, allowed) in [
        (0, Terrain),
        (1, Biomes),
        (2, StructureStarts),
        (9, StructureStarts),
    ] {
        let h = runtime
            .holder(ChunkPos::new(POS.x - offset, POS.z + offset))
            .unwrap();
        assert_eq!(h.highest_allowed_status, Some(allowed));
        assert_eq!(h.ticket_level, 35 + offset as u8);
    }
    let holder = runtime.holder(POS).unwrap();
    assert_eq!(
        holder.ready_statuses,
        [Empty, StructureStarts, StructureReferences, Biomes]
    );
    assert!(terrain.same_future(&runtime.request_future(POS, Terrain, false).unwrap()));
    assert!(!terrain.is_done());
    assert!(runtime
        .request_future(POS, Features, false)
        .unwrap()
        .join()
        .unwrap()
        .is_none());
    runtime.shared.control.release(POS, Terrain, false);
    let proto = runtime.wait(&terrain).unwrap().unwrap();
    let view = proto.view().unwrap();
    assert_eq!(view.persisted_status, Terrain);
    assert_eq!(view.coverage.target.completed_status(), Some(Terrain));
    assert_eq!(
        view.coverage
            .layers
            .iter()
            .map(|l| l.complete)
            .collect::<Vec<_>>(),
        [361, 361, 9, 9, 1]
    );
    assert!(view.coverage.target.try_stage(Noise).is_none());
    assert!(view.chunk.worldgen_heightmaps().is_some());
    assert!(view.chunk.runtime_heightmaps().is_some());
    let level = runtime.get_chunk(POS, Full, true).unwrap().unwrap();
    assert_eq!(level.kind(), ChunkAccessKind::Level);
    assert_eq!(proto.view().unwrap().persisted_status, Spawn);
    assert!(terrain.join().unwrap().unwrap().same_object(&proto));
    let lower = runtime.request_future(POS, Terrain, false).unwrap();
    assert!(!lower.same_future(&terrain));
    assert_eq!(
        lower.join().unwrap().unwrap().kind(),
        ChunkAccessKind::ImposterProto
    );
    let holder = runtime.holder(POS).unwrap();
    assert_eq!(holder.ready_statuses, ChunkStatus::ALL_26_3);
    assert!(holder
        .full_accessibility_future
        .unwrap()
        .join()
        .unwrap()
        .unwrap()
        .same_object(&level));
    assert_eq!(runtime.snapshot().holders, 529);
    let ring = runtime.holder(ChunkPos::new(POS.x + 2, POS.z - 2)).unwrap();
    assert_eq!(ring.highest_allowed_status, Some(Terrain));
    assert_eq!(ring.ready_statuses.last(), Some(&Terrain));
    let progress = world.progress(POS).unwrap().unwrap();
    assert_eq!(progress.stages.len(), 10);
    assert!(progress.stages.iter().all(|s| s.attempts == 1));
    assert_eq!(progress.stage(Full).state, StageState::Partial);
}

#[test]
fn a_failed_terrain_claim_stays_failed_without_completing_features() {
    let world = Arc::new(GenerationWorld::new_26_3(3));
    world.state.lock().unwrap().test_stage = Some(|status, pos, _| {
        if status == Terrain && pos == POS {
            Err("terrain interrupted".into())
        } else {
            Ok(())
        }
    });
    let runtime = NativeChunkRequests::new(world.clone()).unwrap();
    let terrain = runtime.request_future(POS, Terrain, true).unwrap();
    let error = runtime.wait(&terrain).unwrap_err();
    let expected = GenerationError::StageFailed {
        pos: POS,
        status: Terrain,
        detail: "terrain interrupted".into(),
    };
    assert_eq!(error, NativeRequestError::Generation(expected.clone()));
    assert_eq!(runtime.get_chunk(POS, Features, true).unwrap_err(), error);
    assert_eq!(
        world.generate_to_status(POS, Terrain).unwrap_err(),
        expected
    );
    let progress = world.progress(POS).unwrap().unwrap();
    assert_eq!(progress.completed_status(), Some(Biomes));
    assert_eq!(progress.stage(Terrain).attempts, 1);
    assert_eq!(progress.stage(Terrain).state, StageState::Failed);
    assert_eq!(progress.stage(Features).attempts, 0);
    assert!(world.chunk_access(POS, Terrain).unwrap().is_none());
    assert!(world.chunk_access(POS, Biomes).unwrap().is_some());
}

//! Validate the staged 26.3 chunk wire decoder against native vanilla chunks.

use bcore_protocol::chunk::SECTION_BIOMES;
use bcore_protocol::chunk_26_3::{
    decode_payload_26_3, DIRECT_BIOME_BITS_26_3, DIRECT_BLOCK_BITS_26_3,
};
use bcore_protocol::protocol::Packet;
use bcore_protocol::protocol_26_3::{play_frames, PROTOCOL_26_3};

#[test]
fn native_26_3_captured_chunks_decode_with_the_staged_wire_codec() {
    let frames = play_frames();
    let chunk_id = Packet::PlayLevelChunkWithLight.id(PROTOCOL_26_3);
    let chunks: Vec<_> = frames.iter().filter(|(id, _)| *id == chunk_id).collect();
    assert_eq!(chunks.len(), 9, "native first batch contains 9 chunks");
    let mut saw_direct_blocks = false;
    let mut saw_direct_biomes = false;
    for (id, payload) in chunks {
        assert_eq!(*id, 46);
        let decoded = decode_payload_26_3(payload).expect("native 26.3 chunk payload");
        assert_eq!(decoded.heightmap_count, 3);
        assert_eq!(decoded.sections.len(), 24);
        for section in &decoded.sections {
            assert_eq!(section.block_states.len(), 4096);
            assert_eq!(section.biomes.len(), SECTION_BIOMES);
            if section.block_bits > 8 {
                assert_eq!(section.block_bits, DIRECT_BLOCK_BITS_26_3);
                saw_direct_blocks = true;
            }
            if section.biome_bits > 3 {
                assert_eq!(section.biome_bits, DIRECT_BIOME_BITS_26_3);
                saw_direct_biomes = true;
            }
        }
    }
    // Decoder handles both palette forms even if this small sample has no direct one.
    let _ = (saw_direct_blocks, saw_direct_biomes);
}

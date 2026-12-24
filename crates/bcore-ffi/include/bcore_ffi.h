#ifndef BCORE_FFI_H
#define BCORE_FFI_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Version 1: read-only status/health boundary. No write endpoints. */
uint32_t bcore_ffi_abi_version(void);

/* Default isolated in-memory 26.3 snapshot. Returned strings are static. */
const char *bcore_ffi_health_json(void);
const char *bcore_ffi_metrics_json(void);
const char *bcore_ffi_players_json(void);

/* Integer-handle server snapshots (0 means failure). */
uint64_t bcore_ffi_server_create(void);
uint64_t bcore_ffi_server_create_with_view_distance(int32_t view_distance);
int32_t bcore_ffi_server_destroy(uint64_t handle);

/*
 * Read-only JSON responses matching GET /health, /metrics and /players from
 * the HTTP control API. Returned pointers are owned by the FFI cache and stay
 * valid until the next response request for the same handle or destroy/free.
 * Returns NULL for an unknown handle.
 */
const char *bcore_ffi_server_health_json(uint64_t handle);
const char *bcore_ffi_server_metrics_json(uint64_t handle);
const char *bcore_ffi_server_players_json(uint64_t handle);

int32_t bcore_ffi_server_player_count(uint64_t handle);
int32_t bcore_ffi_server_view_distance(uint64_t handle);
int32_t bcore_ffi_server_protocol(uint64_t handle);
int32_t bcore_ffi_server_data_version(uint64_t handle);

#ifdef __cplusplus
}
#endif

#endif

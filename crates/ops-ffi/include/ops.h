#pragma once
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct RuntimeHandle RuntimeHandle;
// Callbacks run on worker threads. Event and bytes arguments are borrowed for
// the call. Only done's JSON is owned: release it once with ops_free_string.
// Keep contexts alive until shutdown returns. Do not shut down from a callback.
typedef void (*OpsEventCallback)(void *, const char *topic, const char *json);
typedef void (*OpsBytesCallback)(void *, const char *stream, const uint8_t *, size_t);
typedef void (*OpsDoneCallback)(void *, uint64_t request, bool success, char *json);
// Return strdup'd JSON (freed by Rust using free), or NULL for a host error.
typedef char *(*OpsHostCallback)(void *, const char *action, const char *args);
RuntimeHandle *ops_runtime_init(const char *app_data_dir, OpsEventCallback, void *ctx);
// Shutdown must be serialized with all other entry points. It invalidates the
// handle, drains callbacks and cancels outstanding requests. NULL is allowed.
void ops_runtime_shutdown(RuntimeHandle *);
void ops_set_bytes_callback(RuntimeHandle *, OpsBytesCallback, void *ctx);
void ops_set_host_callback(RuntimeHandle *, OpsHostCallback, void *ctx);
// Input buffers are copied before return. True guarantees one done callback,
// including cancellation at shutdown. False means invalid input, no callback.
bool ops_invoke(RuntimeHandle *, const char *method, const char *json_args,
                uint64_t req_id, OpsDoneCallback, void *ctx);
void ops_free_string(char *);
bool ops_pty_write(RuntimeHandle *, const char *shell, const uint8_t *, size_t);
bool ops_pty_resize(RuntimeHandle *, const char *shell, uint32_t cols, uint32_t rows);
#ifdef __cplusplus
}
#endif

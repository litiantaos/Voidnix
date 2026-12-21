#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*VoidnixRecordFinishCallback)(int ok, long long duration_ms, const char *error);
void voidnix_record_set_finish_callback(VoidnixRecordFinishCallback callback);
bool voidnix_record_start(uint32_t display_id, double sel_x, double sel_y, double sel_w,
                          double sel_h, double scale, int fps, bool system_audio, bool microphone,
                          const char *path, char *error_buffer, size_t error_buffer_len);
void voidnix_record_stop(void);
void voidnix_record_abort(void);

#ifdef __cplusplus
}
#endif

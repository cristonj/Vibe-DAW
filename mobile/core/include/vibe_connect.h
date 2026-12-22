#pragma once
#ifdef __cplusplus
extern "C" {
#endif
/* Blocking. Free the returned UTF-8 JSON with vibe_free. */
char *vibe_call(const char *dir, const char *request_json);
void vibe_free(char *response);
#ifdef __cplusplus
}
#endif

#ifndef TOPSAP_CORE_H
#define TOPSAP_CORE_H

#include <stddef.h>
#include <stdint.h>

typedef struct CoreHandle CoreHandle;

CoreHandle *topsap_create(const char *data_dir);
void topsap_destroy(CoreHandle *handle);
char *topsap_call(CoreHandle *handle, const char *command, const char *args_json);
char *topsap_poll_event(CoreHandle *handle, uint32_t timeout_ms);
int32_t topsap_attach_vpn(CoreHandle *handle);
int32_t topsap_attach_vpn_failed(CoreHandle *handle, const char *error);
int32_t topsap_vpn_uplink(CoreHandle *handle, const uint8_t *data, size_t len);
int32_t topsap_vpn_downlink_wait(CoreHandle *handle, uint8_t *out, size_t cap, uint32_t timeout_ms);
void topsap_free_string(char *ptr);

#endif

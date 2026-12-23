#include <cstring>
#include <string>
#include <vector>
#include "napi/native_api.h"

extern "C" {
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
}

namespace {
CoreHandle *g_handle = nullptr;

std::string read_string(napi_env env, napi_value value) {
    size_t size = 0;
    napi_get_value_string_utf8(env, value, nullptr, 0, &size);
    std::vector<char> buffer(size + 1, '\0');
    napi_get_value_string_utf8(env, value, buffer.data(), buffer.size(), &size);
    return std::string(buffer.data(), size);
}

napi_value make_string(napi_env env, const std::string &text) {
    napi_value result = nullptr;
    napi_create_string_utf8(env, text.c_str(), text.size(), &result);
    return result;
}

napi_value js_null(napi_env env) {
    napi_value result = nullptr;
    napi_get_null(env, &result);
    return result;
}

napi_value init(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1] = {nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    if (argc < 1) return make_string(env, "false");
    if (g_handle != nullptr) {
        topsap_destroy(g_handle);
        g_handle = nullptr;
    }
    std::string dir = read_string(env, args[0]);
    g_handle = topsap_create(dir.c_str());
    return make_string(env, g_handle != nullptr ? "true" : "false");
}

napi_value close(napi_env env, napi_callback_info) {
    if (g_handle != nullptr) {
        topsap_destroy(g_handle);
        g_handle = nullptr;
    }
    return js_null(env);
}

napi_value call(napi_env env, napi_callback_info info) {
    size_t argc = 2;
    napi_value args[2] = {nullptr, nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    if (g_handle == nullptr || argc < 2) {
        return make_string(env, "{\"ok\":false,\"error\":\"核心句柄为空\"}");
    }
    std::string command = read_string(env, args[0]);
    std::string args_json = read_string(env, args[1]);
    char *response = topsap_call(g_handle, command.c_str(), args_json.c_str());
    if (response == nullptr) {
        return make_string(env, "{\"ok\":false,\"error\":\"核心未返回结果\"}");
    }
    std::string text(response);
    topsap_free_string(response);
    return make_string(env, text);
}

napi_value poll_event(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1] = {nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    if (g_handle == nullptr) return js_null(env);
    int32_t timeout = 0;
    if (argc >= 1) napi_get_value_int32(env, args[0], &timeout);
    char *event = topsap_poll_event(g_handle, timeout < 0 ? 0 : static_cast<uint32_t>(timeout));
    if (event == nullptr) return js_null(env);
    std::string text(event);
    topsap_free_string(event);
    return make_string(env, text);
}

napi_value attach_vpn(napi_env env, napi_callback_info) {
    napi_value result = nullptr;
    int32_t attached = g_handle == nullptr ? 0 : topsap_attach_vpn(g_handle);
    napi_create_int32(env, attached, &result);
    return result;
}

napi_value attach_vpn_failed(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1] = {nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    if (g_handle != nullptr && argc >= 1) {
        std::string message = read_string(env, args[0]);
        topsap_attach_vpn_failed(g_handle, message.c_str());
    }
    return js_null(env);
}

napi_value uplink(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1] = {nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    napi_value result = nullptr;
    int32_t ok = 0;
    if (g_handle != nullptr && argc >= 1) {
        void *data = nullptr;
        size_t length = 0;
        if (napi_get_arraybuffer_info(env, args[0], &data, &length) == napi_ok && length <= 65535) {
            ok = topsap_vpn_uplink(g_handle, static_cast<const uint8_t *>(data), length);
        }
    }
    napi_create_int32(env, ok, &result);
    return result;
}

napi_value downlink_wait(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value args[1] = {nullptr};
    napi_get_cb_info(env, info, &argc, args, nullptr, nullptr);
    if (g_handle == nullptr) return js_null(env);
    int32_t timeout = 0;
    if (argc >= 1) napi_get_value_int32(env, args[0], &timeout);
    std::vector<uint8_t> buffer(65535);
    int32_t length = topsap_vpn_downlink_wait(
        g_handle,
        buffer.data(),
        buffer.size(),
        timeout < 0 ? 0 : static_cast<uint32_t>(timeout)
    );
    if (length <= 0) return js_null(env);
    napi_value array = nullptr;
    void *raw = nullptr;
    napi_create_arraybuffer(env, static_cast<size_t>(length), &raw, &array);
    std::memcpy(raw, buffer.data(), static_cast<size_t>(length));
    return array;
}

napi_value Init(napi_env env, napi_value exports) {
    napi_property_descriptor desc[] = {
        {"init", nullptr, init, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"close", nullptr, close, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"call", nullptr, call, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"pollEvent", nullptr, poll_event, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"attachVpn", nullptr, attach_vpn, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"attachVpnFailed", nullptr, attach_vpn_failed, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"uplink", nullptr, uplink, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"downlinkWait", nullptr, downlink_wait, nullptr, nullptr, nullptr, napi_default, nullptr},
    };
    napi_define_properties(env, exports, sizeof(desc) / sizeof(desc[0]), desc);
    return exports;
}
}

static napi_module topsap_module = {
    .nm_version = 1,
    .nm_flags = 0,
    .nm_filename = nullptr,
    .nm_register_func = Init,
    .nm_modname = "topsap",
    .nm_priv = nullptr,
    .reserved = {0},
};

extern "C" __attribute__((constructor)) void RegisterTopSapModule(void) {
    napi_module_register(&topsap_module);
}

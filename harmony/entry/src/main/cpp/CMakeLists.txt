cmake_minimum_required(VERSION 3.5.0)
project(topsap_napi)

set(TOPSAP_LIB_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../../../../../target/harmony/arm64-v8a" CACHE PATH "Rust 静态库目录")

add_library(topsap SHARED napi_init.cpp)
target_link_libraries(topsap PUBLIC
    libace_napi.z.so
    ${TOPSAP_LIB_DIR}/libtopsap_mobile.a
    dl
)

cmake_minimum_required(VERSION 3.22)

if(CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
    project(finn-tools LANGUAGES CXX)
    set(CMAKE_CXX_STANDARD 20)
    set(CMAKE_CXX_STANDARD_REQUIRED ON)
endif()

find_package(Qt6 REQUIRED COMPONENTS Core Gui Svg)
include(GNUInstallDirs)

set(finn_rust_open_default OFF)
if(CMAKE_SYSTEM_NAME STREQUAL "Linux" AND NOT CMAKE_CROSSCOMPILING)
    find_program(FINN_RUSTC rustc)
    if(FINN_RUSTC)
        execute_process(COMMAND "${FINN_RUSTC}" --version
                        OUTPUT_VARIABLE rust_version ERROR_QUIET)
        if(rust_version MATCHES "^rustc ([0-9]+[.][0-9]+[.][0-9]+)" AND
           CMAKE_MATCH_1 VERSION_GREATER_EQUAL "1.74.0")
            set(finn_rust_open_default ON)
        endif()
    endif()
endif()
option(FINN_RUST_OPEN "Use Rust finn-open on native Linux" ${finn_rust_open_default})
if(FINN_RUST_OPEN)
    if(CMAKE_CROSSCOMPILING OR NOT CMAKE_SYSTEM_NAME STREQUAL "Linux")
        message(FATAL_ERROR "Rust finn-open requires a native Linux build")
    endif()
    find_program(FINN_RUSTC rustc REQUIRED)
    set(open_src "${CMAKE_CURRENT_SOURCE_DIR}/../rust/tools/src/bin/finn-open.rs")
    set(open_bin "${CMAKE_CURRENT_BINARY_DIR}/rust/finn-open")
    add_custom_command(OUTPUT "${open_bin}"
        COMMAND ${CMAKE_COMMAND} -E make_directory "${CMAKE_CURRENT_BINARY_DIR}/rust"
        COMMAND "${FINN_RUSTC}" --edition 2021 -O "${open_src}" -o "${open_bin}"
        DEPENDS "${open_src}" VERBATIM)
    add_custom_target(finn-open ALL DEPENDS "${open_bin}")
    install(PROGRAMS "${open_bin}" DESTINATION "${CMAKE_INSTALL_BINDIR}")
else()
    add_executable(finn-open finn_open.cpp ../src/session/client.cpp)
    target_include_directories(finn-open PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/../src)
    install(TARGETS finn-open RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
endif()

add_executable(finn-display
    finn_display.cpp
    ../src/system/display_modes.cpp
    ../src/system/login_session.cpp
    ../src/system/accounts.cpp
)
target_include_directories(finn-display PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/../src)
target_link_libraries(finn-display PRIVATE Qt6::Core)

add_executable(finn-accounts
    finn-accounts.cpp
    ../src/system/accounts.cpp
)
target_include_directories(finn-accounts PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/../src)

add_executable(finn-cursors
    finn_cursors.cpp
)
target_link_libraries(finn-cursors PRIVATE
    Qt6::Core
    Qt6::Gui
    Qt6::Svg
)


if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    enable_language(C)
    find_package(PkgConfig REQUIRED)
    pkg_check_modules(DESKTOP_CLIENT REQUIRED IMPORTED_TARGET wayland-client xkbcommon)
    include(../src/protocol/desktop.cmake)
    add_executable(finn-mcp finn_mcp.cpp ../src/session/client.cpp)
    finn_desktop_protocol(finn-mcp client)
    target_include_directories(finn-mcp PRIVATE ../src)
    target_link_libraries(finn-mcp PRIVATE Qt6::Gui PkgConfig::DESKTOP_CLIENT)
    install(TARGETS finn-mcp RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
endif()

# The login service needs PAM headers and libpam; a host without them must
# still configure and build the rest of the tree. The VM is where it is built
# and installed.
find_library(PAM_LIBRARY pam)
find_path(PAM_INCLUDE_DIR security/pam_appl.h)
if(PAM_LIBRARY AND PAM_INCLUDE_DIR)
    add_executable(finn-login-auth finn-login-auth.cpp ../src/system/login_session.cpp
                                       ../src/system/accounts.cpp)
    target_include_directories(finn-login-auth PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/../src ${PAM_INCLUDE_DIR})
    target_link_libraries(finn-login-auth PRIVATE ${PAM_LIBRARY})
    install(TARGETS finn-login-auth RUNTIME DESTINATION "${CMAKE_INSTALL_LIBEXECDIR}")
else()
    message(STATUS "pam not found: finn-login-auth is not built on this host")
endif()

install(TARGETS finn-cursors finn-display RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
install(FILES finn-display.sudoers DESTINATION "${CMAKE_INSTALL_DATADIR}/finn")
install(TARGETS finn-accounts RUNTIME DESTINATION "${CMAKE_INSTALL_LIBEXECDIR}")
install(FILES ../base/apple-silicon/mkinitcpio-apple-silicon.conf ../base/apple-silicon/mesa-agx-env.sh
        DESTINATION "${CMAKE_INSTALL_DATADIR}/finn")
install(PROGRAMS finn-guest-tools finn-sdk finn-apple-wifi finn-macbook-setup finn-t2-firmware finn-apple-silicon-setup finn-16k-audit finn-wifi-join finn-vpn finn-proxy DESTINATION "${CMAKE_INSTALL_BINDIR}")
install(PROGRAMS finn-oobe-apply finn-touch-id finn-touch-id-ready DESTINATION "${CMAKE_INSTALL_LIBEXECDIR}")

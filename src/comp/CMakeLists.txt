cmake_minimum_required(VERSION 3.22)

if(CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
    project(finn-comp VERSION 1.0.0 LANGUAGES CXX)
    set(CMAKE_CXX_STANDARD 20)
    set(CMAKE_CXX_STANDARD_REQUIRED ON)
    find_package(FinnSDK REQUIRED)
endif()

find_package(Qt6 REQUIRED COMPONENTS Core Gui Qml Quick)
find_package(Qt6 COMPONENTS WaylandCompositor ShaderTools QUIET)
find_package(Qt6 COMPONENTS GuiPrivate QUIET)
find_package(PkgConfig QUIET)
if(PkgConfig_FOUND)
    pkg_check_modules(LIBSYSTEMD QUIET IMPORTED_TARGET libsystemd)
    pkg_check_modules(LIBINPUT QUIET IMPORTED_TARGET libinput)
    pkg_check_modules(LIBUDEV QUIET IMPORTED_TARGET libudev)
endif()

set(CMAKE_AUTOMOC ON)

# Pure C++20 compositor core library (no Qt Wayland dependency; unit-tested on host & target)
add_library(finncomp_core STATIC
    core/scene_stack.hpp
    core/snap_layout.hpp
    core/workspace_model.cpp
    core/workspace_model.hpp
    core/input_router.cpp
    core/input_router.hpp
    core/pointer_morph.cpp
    core/pointer_morph.hpp
)
target_include_directories(finncomp_core PUBLIC
    ${CMAKE_CURRENT_SOURCE_DIR}/..
)

set_source_files_properties(qml/CompositorScene.qml PROPERTIES
    QT_RESOURCE_ALIAS "CompositorScene.qml"
)

set(FINNCOMP_QML_FILES
    qml/CompositorScene.qml
)
if(Qt6WaylandCompositor_FOUND)
    set_source_files_properties(qml/WaylandCompositorScene.qml PROPERTIES
        QT_RESOURCE_ALIAS "WaylandCompositorScene.qml"
    )
    list(APPEND FINNCOMP_QML_FILES qml/WaylandCompositorScene.qml)
endif()

qt_add_executable(finn-comp
    backdrop_item.cpp
    client_surface_item.hpp
    rounded_clip_item.hpp
    backdrop_item.hpp
    ../common/pointer_painter.cpp
    ../system/display_modes.cpp
    cursor_item.cpp
    cursor_item.hpp
    main.cpp
    server.cpp
    server.hpp
)

qt_add_qml_module(finn-comp
    URI FinnComp
    VERSION 1.0
    RESOURCE_PREFIX /qt/qml
    QML_FILES
        ${FINNCOMP_QML_FILES}
)

if(Qt6ShaderTools_FOUND AND COMMAND qt6_add_shaders)
    qt6_add_shaders(finn-comp "finncomp_shaders"
        PREFIX "/finncomp/shaders"
        FILES
            shaders/dual_kawase_blur.frag
    )
endif()

target_include_directories(finn-comp PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}/..
)

target_link_libraries(finn-comp PRIVATE
    finncomp_core
    FinnSDK::FinnUIQml
    Qt6::Core
    Qt6::Gui
    Qt6::Qml
    Qt6::Quick
)

if(Qt6WaylandCompositor_FOUND)
    target_compile_definitions(finn-comp PRIVATE FINN_HAVE_QT_WAYLAND_COMPOSITOR=1)
    target_link_libraries(finn-comp PRIVATE Qt6::WaylandCompositor)

    if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
        enable_language(C)
        find_package(PkgConfig REQUIRED)
        pkg_check_modules(DESKTOP_SERVER REQUIRED IMPORTED_TARGET wayland-server)
        include(../protocol/desktop.cmake)
        finn_desktop_protocol(finn-comp server)
        target_sources(finn-comp PRIVATE desktop.cpp ../system/login_session.cpp ../system/accounts.cpp)
        target_link_libraries(finn-comp PRIVATE PkgConfig::DESKTOP_SERVER)
        target_compile_definitions(finn-comp PRIVATE FINN_DESKTOP_PROTOCOL=1)
    endif()

    # QWaylandCompositor needs a server-side wp_fractional_scale_v1
    # implementation even when Qt clients support the protocol.
    # Without it Chromium-family/GDK clients cannot follow the display
    # scale (wl_output.scale stays 1) except via a forced device scale
    # factor, which crops their frames inside their own buffers.
    find_program(WAYLAND_SCANNER_EXECUTABLE wayland-scanner)
    if(PkgConfig_FOUND AND WAYLAND_SCANNER_EXECUTABLE)
        pkg_check_modules(WAYLAND_PROTOCOLS QUIET wayland-protocols)
        pkg_check_modules(WAYLAND_SERVER QUIET IMPORTED_TARGET wayland-server)
    endif()
    if(WAYLAND_SCANNER_EXECUTABLE AND WAYLAND_PROTOCOLS_FOUND AND WAYLAND_SERVER_FOUND)
        pkg_get_variable(FINN_WL_PROTOCOLS_DIR wayland-protocols pkgdatadir)
        set(FINN_FRACTIONAL_XML "${FINN_WL_PROTOCOLS_DIR}/staging/fractional-scale/fractional-scale-v1.xml")
        if(EXISTS "${FINN_FRACTIONAL_XML}")
            set(FINN_FRACTIONAL_GEN_DIR "${CMAKE_CURRENT_BINARY_DIR}/generated")
            file(MAKE_DIRECTORY "${FINN_FRACTIONAL_GEN_DIR}")
            add_custom_command(
                OUTPUT "${FINN_FRACTIONAL_GEN_DIR}/finn-fractional-scale-v1-protocol.h"
                       "${FINN_FRACTIONAL_GEN_DIR}/finn-fractional-scale-v1-protocol.c"
                COMMAND "${WAYLAND_SCANNER_EXECUTABLE}" server-header "${FINN_FRACTIONAL_XML}"
                        "${FINN_FRACTIONAL_GEN_DIR}/finn-fractional-scale-v1-protocol.h"
                COMMAND "${WAYLAND_SCANNER_EXECUTABLE}" private-code "${FINN_FRACTIONAL_XML}"
                        "${FINN_FRACTIONAL_GEN_DIR}/finn-fractional-scale-v1-protocol.c"
                DEPENDS "${FINN_FRACTIONAL_XML}"
                COMMENT "Generating wp_fractional_scale_v1 protocol code")
            target_sources(finn-comp PRIVATE
                fractional_scale.cpp
                "${FINN_FRACTIONAL_GEN_DIR}/finn-fractional-scale-v1-protocol.c")
            target_include_directories(finn-comp PRIVATE "${FINN_FRACTIONAL_GEN_DIR}")
            target_compile_definitions(finn-comp PRIVATE FINN_HAVE_FRACTIONAL_SCALE=1)
            target_link_libraries(finn-comp PRIVATE PkgConfig::WAYLAND_SERVER)
        endif()
        set(FINN_GESTURES_XML "${FINN_WL_PROTOCOLS_DIR}/unstable/pointer-gestures/pointer-gestures-unstable-v1.xml")
        if(EXISTS "${FINN_GESTURES_XML}")
            set(FINN_GESTURES_GEN_DIR "${CMAKE_CURRENT_BINARY_DIR}/generated")
            file(MAKE_DIRECTORY "${FINN_GESTURES_GEN_DIR}")
            add_custom_command(
                OUTPUT "${FINN_GESTURES_GEN_DIR}/finn-pointer-gestures-v1-protocol.h"
                       "${FINN_GESTURES_GEN_DIR}/finn-pointer-gestures-v1-protocol.c"
                COMMAND "${WAYLAND_SCANNER_EXECUTABLE}" server-header "${FINN_GESTURES_XML}"
                        "${FINN_GESTURES_GEN_DIR}/finn-pointer-gestures-v1-protocol.h"
                COMMAND "${WAYLAND_SCANNER_EXECUTABLE}" private-code "${FINN_GESTURES_XML}"
                        "${FINN_GESTURES_GEN_DIR}/finn-pointer-gestures-v1-protocol.c"
                DEPENDS "${FINN_GESTURES_XML}"
                COMMENT "Generating zwp_pointer_gestures_v1 protocol code")
            target_sources(finn-comp PRIVATE
                pointer_gestures.cpp
                "${FINN_GESTURES_GEN_DIR}/finn-pointer-gestures-v1-protocol.c")
            target_include_directories(finn-comp PRIVATE "${FINN_GESTURES_GEN_DIR}")
            target_compile_definitions(finn-comp PRIVATE FINN_HAVE_POINTER_GESTURES=1)
            target_link_libraries(finn-comp PRIVATE PkgConfig::WAYLAND_SERVER)
        endif()
    endif()
endif()

if(Qt6GuiPrivate_FOUND)
    target_compile_definitions(finn-comp PRIVATE FINN_HAVE_GUI_PRIVATE=1)
    target_link_libraries(finn-comp PRIVATE Qt6::GuiPrivate)
endif()

if(LIBSYSTEMD_FOUND)
    target_compile_definitions(finn-comp PRIVATE FINN_HAVE_SYSTEMD=1)
    target_link_libraries(finn-comp PRIVATE PkgConfig::LIBSYSTEMD)
endif()

if(LIBINPUT_FOUND AND LIBUDEV_FOUND)
    target_compile_definitions(finn-comp PRIVATE FINN_HAVE_LIBINPUT=1)
    target_link_libraries(finn-comp PRIVATE PkgConfig::LIBINPUT PkgConfig::LIBUDEV)
endif()

include(GNUInstallDirs)
install(TARGETS finn-comp RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")

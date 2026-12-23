cmake_minimum_required(VERSION 3.22)

if(CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
    project(recovery-mode LANGUAGES CXX)
    set(CMAKE_CXX_STANDARD 20)
    set(CMAKE_CXX_STANDARD_REQUIRED ON)
    find_package(FinnSDK REQUIRED)
endif()

set(CMAKE_AUTOMOC ON)
find_package(Qt6 REQUIRED COMPONENTS DBus Network Concurrent LinguistTools)

if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    find_package(PkgConfig REQUIRED)
    pkg_check_modules(RECOVERY_XKB REQUIRED IMPORTED_TARGET xkbcommon)
endif()

set(recovery_sources
    main.cpp
    ../../src/common/pointer_painter.cpp
    ../../src/comp/core/pointer_morph.cpp
    finn_terminal_widget.hpp
    finn_terminal_widget.cpp
    ../../src/recovery/recovery_engine.cpp
    ../../src/system/desktop_services.cpp
    ../../src/system/sys_files.cpp
)

function(configure_recovery target)
    target_include_directories(${target} PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/../../src
    )
    target_link_libraries(${target} PRIVATE FinnSDK::FinnUI Qt6::DBus Qt6::Network Qt6::Concurrent)
    if(TARGET PkgConfig::RECOVERY_XKB)
        target_link_libraries(${target} PRIVATE PkgConfig::RECOVERY_XKB)
    endif()
    if(UNIX AND NOT APPLE)
        target_link_libraries(${target} PRIVATE util)
    endif()
endfunction()

add_executable(recovery-mode ${recovery_sources})
configure_recovery(recovery-mode)
set(recovery_targets recovery-mode)

option(FINN_RECOVERY_TESTS "Build the offscreen recovery navigation test" OFF)
if(FINN_RECOVERY_TESTS)
    find_package(Qt6 REQUIRED COMPONENTS Test)
    add_executable(test-recovery-ui ${recovery_sources})
    configure_recovery(test-recovery-ui)
    target_compile_definitions(test-recovery-ui PRIVATE FINN_RECOVERY_TESTS)
    target_link_libraries(test-recovery-ui PRIVATE Qt6::Test)
    list(APPEND recovery_targets test-recovery-ui)
endif()

# The live desktop and its language packs may be unavailable during repairs.
qt_add_translations(
    TARGETS ${recovery_targets}
    SOURCES main.cpp ../../src/recovery/recovery_engine.cpp
    TS_FILES recovery_de.ts
    RESOURCE_PREFIX "/recovery"
    LUPDATE_OPTIONS -no-obsolete -locations none
)

# XKB supplies the layout identifiers at runtime. Keep these entries out of
# lupdate, which would remove them when scanning the C++ sources.
qt_add_lrelease(
    TS_FILES recovery_keyboards_de.ts
    QM_FILES_OUTPUT_VARIABLE keyboard_catalogs
)
foreach(target IN LISTS recovery_targets)
    qt_add_resources(${target} "${target}_keyboards"
        PREFIX "/recovery"
        BASE "${CMAKE_CURRENT_BINARY_DIR}"
        FILES ${keyboard_catalogs}
    )
endforeach()

include(GNUInstallDirs)
install(TARGETS recovery-mode RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
install(CODE "execute_process(COMMAND \${CMAKE_COMMAND} -E create_symlink recovery-mode \"\$ENV{DESTDIR}\${CMAKE_INSTALL_PREFIX}/${CMAKE_INSTALL_BINDIR}/finn-recovery\")")

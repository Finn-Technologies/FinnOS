cmake_minimum_required(VERSION 3.22)

enable_language(ASM)
find_package(ZLIB REQUIRED)
find_package(ICU COMPONENTS i18n uc QUIET)
find_package(Qt6 COMPONENTS Widgets QUIET)

add_executable(finn-darwin
    main.cpp
    plist.cpp
    framework_coverage.cpp
    icns.cpp
    installer.cpp
    objc_runtime.cpp
    objc_msgsend.S
    libsystem.cpp
    foundation.cpp
    coregraphics.cpp
    swift_runtime.cpp
    swift_values.cpp
    compat_symbols.cpp
    main_nib.cpp
    asset_catalog.cpp
    lzfse.cpp
    appkit_layout.cpp
    appkit_grid.cpp
    appkit_toolbar.cpp
    appkit_bridge.cpp
    macho_loader.cpp
    carbon_compat.cpp
    swiftui/abi_metadata.cpp
    swiftui/swift_runtime_ext.cpp
    swiftui/views_and_scene.cpp
    swiftui/state_and_combine.cpp
    swiftui/registry.cpp
    swiftui/foundation_overlay.cpp
    swiftui/render_graph.cpp
    swiftui/stdlib_metadata.cpp
    swiftui/hashable.cpp
    late_frameworks.cpp
    workspace_shims.cpp
    ../compat/desktop_entry.cpp
)

target_include_directories(finn-darwin PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}/..
)

target_link_libraries(finn-darwin PRIVATE
    ZLIB::ZLIB
    ${CMAKE_DL_LIBS}
)

if(ICU_FOUND)
    set_property(SOURCE foundation.cpp swift_values.cpp APPEND PROPERTY COMPILE_DEFINITIONS FINN_DARWIN_ICU=1)
    target_link_libraries(finn-darwin PRIVATE ICU::i18n ICU::uc)
else()
    message(STATUS "finn-darwin: ICU unavailable, date templates and Unicode normalization disabled")
endif()

if(Qt6Widgets_FOUND)
    target_compile_definitions(finn-darwin PRIVATE FINN_DARWIN_QT6)
    target_link_libraries(finn-darwin PRIVATE Qt6::Widgets FinnSDK::FinnUI)
endif()

include(GNUInstallDirs)
install(TARGETS finn-darwin RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")

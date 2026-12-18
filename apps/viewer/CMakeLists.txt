cmake_minimum_required(VERSION 3.22)

if(CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
    project(finn-viewer LANGUAGES CXX)
    set(CMAKE_CXX_STANDARD 20)
    set(CMAKE_CXX_STANDARD_REQUIRED ON)
    find_package(FinnSDK REQUIRED)
    add_subdirectory(../../src/printing printing)
endif()

find_package(Qt6 REQUIRED COMPONENTS Core Gui Qml Quick QuickControls2 Svg Pdf PdfQuick)
set(CMAKE_AUTOMOC ON)

qt_add_executable(finn-viewer
    main.cpp
    viewer_controller.hpp
    viewer_controller.cpp
)

set_source_files_properties(ui/ViewerApp.qml PROPERTIES QT_RESOURCE_ALIAS ViewerApp.qml)
set_source_files_properties(ui/PdfPane.qml PROPERTIES QT_RESOURCE_ALIAS PdfPane.qml)
qt_add_qml_module(finn-viewer
    URI FinnViewer
    VERSION 1.0
    RESOURCE_PREFIX /qt/qml
    QML_FILES
        ui/ViewerApp.qml
        ui/PdfPane.qml
)

target_include_directories(finn-viewer PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}/../../src
)

target_link_libraries(finn-viewer PRIVATE
    FinnSDK::FinnUIQml
    finnprinting
    Qt6::Svg
    $<$<NOT:$<PLATFORM_ID:Darwin>>:Qt6::Pdf>
    $<$<NOT:$<PLATFORM_ID:Darwin>>:Qt6::PdfQuick>
)

include(GNUInstallDirs)
install(TARGETS finn-viewer RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")

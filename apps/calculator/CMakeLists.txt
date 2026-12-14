cmake_minimum_required(VERSION 3.22)

if(CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
    project(finn-calculator LANGUAGES CXX)
    set(CMAKE_CXX_STANDARD 20)
    set(CMAKE_CXX_STANDARD_REQUIRED ON)
    find_package(FinnSDK REQUIRED)
endif()

find_package(Qt6 REQUIRED COMPONENTS Core Gui Qml Quick QuickControls2 Svg)
set(CMAKE_AUTOMOC ON)

qt_add_executable(finn-calculator
    main.cpp
    calc_engine.hpp
    calc_engine.cpp
    calc_controller.hpp
    calc_controller.cpp
)

set_source_files_properties(ui/CalculatorApp.qml PROPERTIES QT_RESOURCE_ALIAS CalculatorApp.qml)
qt_add_qml_module(finn-calculator
    URI FinnCalculator
    VERSION 1.0
    RESOURCE_PREFIX /qt/qml
    QML_FILES
        ui/CalculatorApp.qml
)

target_include_directories(finn-calculator PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}/../../src
)

target_link_libraries(finn-calculator PRIVATE
    FinnSDK::FinnUIQml
    Qt6::Svg
)

include(GNUInstallDirs)
install(TARGETS finn-calculator RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")

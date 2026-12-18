cmake_minimum_required(VERSION 3.22)

if(CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
    project(finn-settings LANGUAGES CXX)
    set(CMAKE_CXX_STANDARD 20)
    set(CMAKE_CXX_STANDARD_REQUIRED ON)
    find_package(FinnSDK REQUIRED)
    add_subdirectory(../../src/printing printing)
endif()

find_package(Qt6 REQUIRED COMPONENTS Core Gui Qml Quick QuickControls2 DBus Network)
set(CMAKE_AUTOMOC ON)

qt_add_executable(finn-settings
    main.cpp
    settings_controller.hpp
    settings_controller.cpp
    ../../src/system/desktop_services.cpp
    ../../src/system/desktop_services.hpp
    ../../src/system/accounts.cpp
    ../../src/system/display_modes.cpp
    ../../src/system/display_modes.hpp
    ../../src/system/guest_tools.cpp
    ../../src/system/guest_tools.hpp
    ../../src/compat/android_runner.cpp
    ../../src/compat/desktop_entry.cpp
    ../../src/compat/wine_runner.cpp
    ../../src/compat/wine_prefix.cpp
)

set_source_files_properties(ui/SettingsApp.qml PROPERTIES QT_RESOURCE_ALIAS SettingsApp.qml)
set_source_files_properties(ui/AppleWifiPage.qml PROPERTIES QT_RESOURCE_ALIAS AppleWifiPage.qml)
set_source_files_properties(ui/NetworkDetailsPage.qml PROPERTIES QT_RESOURCE_ALIAS NetworkDetailsPage.qml)
set_source_files_properties(ui/WifiJoinPage.qml PROPERTIES QT_RESOURCE_ALIAS WifiJoinPage.qml)
set_source_files_properties(ui/SavedWifiPage.qml PROPERTIES QT_RESOURCE_ALIAS SavedWifiPage.qml)
set_source_files_properties(ui/SavedWifiListPage.qml PROPERTIES QT_RESOURCE_ALIAS SavedWifiListPage.qml)
set_source_files_properties(ui/VpnPage.qml PROPERTIES QT_RESOURCE_ALIAS VpnPage.qml)
set_source_files_properties(ui/ProxyPage.qml PROPERTIES QT_RESOURCE_ALIAS ProxyPage.qml)
set_source_files_properties(ui/SettingsTextField.qml PROPERTIES QT_RESOURCE_ALIAS SettingsTextField.qml)
set_source_files_properties(ui/UpdatePage.qml PROPERTIES QT_RESOURCE_ALIAS UpdatePage.qml)
set_source_files_properties(ui/PrintersPage.qml PROPERTIES QT_RESOURCE_ALIAS PrintersPage.qml)
set_source_files_properties(ui/AccountsPage.qml PROPERTIES QT_RESOURCE_ALIAS AccountsPage.qml)
set_source_files_properties(ui/SettingsSection.qml PROPERTIES QT_RESOURCE_ALIAS SettingsSection.qml)
set_source_files_properties(ui/SettingsRow.qml PROPERTIES QT_RESOURCE_ALIAS SettingsRow.qml)
qt_add_qml_module(finn-settings
    URI FinnSettings
    VERSION 1.0
    RESOURCE_PREFIX /qt/qml
    QML_FILES
        ui/SettingsApp.qml
        ui/AppleWifiPage.qml
        ui/NetworkDetailsPage.qml
        ui/WifiJoinPage.qml
        ui/SavedWifiPage.qml
        ui/SavedWifiListPage.qml
        ui/VpnPage.qml
        ui/ProxyPage.qml
        ui/SettingsTextField.qml
        ui/UpdatePage.qml
        ui/AccountsPage.qml
        ui/PrintersPage.qml
        ui/SettingsSection.qml
        ui/SettingsRow.qml
)

target_include_directories(finn-settings PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}/../../src
)

target_link_libraries(finn-settings PRIVATE
    FinnSDK::FinnUIQml
    finnprinting
    Qt6::DBus
    Qt6::Network
)

include(GNUInstallDirs)
install(TARGETS finn-settings RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")

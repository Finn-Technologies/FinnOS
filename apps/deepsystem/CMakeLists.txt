cmake_minimum_required(VERSION 3.22)

if(CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
    project(finn-deepsystem LANGUAGES CXX)
    set(CMAKE_CXX_STANDARD 20)
    set(CMAKE_CXX_STANDARD_REQUIRED ON)
    find_package(FinnSDK REQUIRED)
endif()

find_package(Qt6 REQUIRED COMPONENTS Core Gui Widgets Network Qml Quick QuickControls2)
set(CMAKE_AUTOMOC ON)

qt_add_executable(finn-deepsystem
    main.cpp
    desktop.hpp
    agent.hpp
    agent.cpp
    coreai.hpp
    coreai.cpp
    ../../src/session/client.cpp
    ../../src/system/sys_files.cpp
)

set(FINN_DEEPSYSTEM_QML_FILES
    ui/DeepSystemApp.qml
    ui/AvatarBadge.qml
    ui/SectionCard.qml
    ui/FormField.qml
    ui/ChatTranscript.qml
    ui/ChatView.qml
    ui/ProfilePage.qml
    ui/ProvidersPage.qml
    ui/ModelsPage.qml
)
foreach(_qml ${FINN_DEEPSYSTEM_QML_FILES})
    get_filename_component(_alias "${_qml}" NAME)
    set_source_files_properties("${_qml}" PROPERTIES QT_RESOURCE_ALIAS "${_alias}")
endforeach()

qt_add_qml_module(finn-deepsystem
    URI FinnDeepSystem
    VERSION 1.0
    RESOURCE_PREFIX /qt/qml
    QML_FILES
        ${FINN_DEEPSYSTEM_QML_FILES}
)

target_include_directories(finn-deepsystem PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}
    ${CMAKE_CURRENT_SOURCE_DIR}/../../src
)

target_link_libraries(finn-deepsystem PRIVATE
    FinnSDK::FinnUIQml
    Qt6::Network
    Qt6::Widgets
)

include(GNUInstallDirs)
install(TARGETS finn-deepsystem RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")

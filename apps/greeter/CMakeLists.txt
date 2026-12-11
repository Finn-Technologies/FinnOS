cmake_minimum_required(VERSION 3.22)

if(CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
    project(finn-greeter LANGUAGES CXX)
    set(CMAKE_CXX_STANDARD 20)
    set(CMAKE_CXX_STANDARD_REQUIRED ON)
    find_package(FinnSDK REQUIRED)
endif()

find_package(Qt6 REQUIRED COMPONENTS Core Gui Qml Quick Network)
set(CMAKE_AUTOMOC ON)

# The protocol module is compiled in rather than linked from a library: the
# greeter and finn-login-auth must speak the table in login_session.cpp, not a
# copy of it.
qt_add_executable(finn-greeter
    main.cpp
    greeter_controller.hpp
    greeter_controller.cpp
    ../../src/system/login_session.cpp
    ../../src/system/accounts.cpp
)

set_source_files_properties(ui/Greeter.qml PROPERTIES QT_RESOURCE_ALIAS Greeter.qml)
qt_add_qml_module(finn-greeter
    URI FinnGreeter
    VERSION 1.0
    RESOURCE_PREFIX /qt/qml
    QML_FILES
        ui/Greeter.qml
)

target_include_directories(finn-greeter PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}/../../src
)

target_link_libraries(finn-greeter PRIVATE
    FinnSDK::FinnUIQml
    Qt6::Network
)

include(GNUInstallDirs)
install(TARGETS finn-greeter RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")

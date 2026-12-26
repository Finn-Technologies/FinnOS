cmake_minimum_required(VERSION 3.22)
if(CMAKE_SOURCE_DIR STREQUAL CMAKE_CURRENT_SOURCE_DIR)
    project(DeepSystem LANGUAGES NONE)
endif()
include(GNUInstallDirs)
find_program(CARGO_EXECUTABLE cargo REQUIRED)

# Cargo tracks the shared SDK, tokens and protocol inputs outside this directory.
set(DEEPSYSTEM_TARGET_DIR "${CMAKE_CURRENT_BINARY_DIR}/cargo" CACHE PATH "DeepSystem Cargo artifacts")
set(client "${DEEPSYSTEM_TARGET_DIR}/release/finn-deepsystem")
add_custom_target(finn-deepsystem ALL
    COMMAND "${CARGO_EXECUTABLE}" build --locked --release
            --manifest-path "${CMAKE_CURRENT_SOURCE_DIR}/Cargo.toml"
            --target-dir "${DEEPSYSTEM_TARGET_DIR}"
    BYPRODUCTS "${client}"
    WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}"
    VERBATIM)
install(PROGRAMS "${client}" DESTINATION "${CMAKE_INSTALL_BINDIR}")

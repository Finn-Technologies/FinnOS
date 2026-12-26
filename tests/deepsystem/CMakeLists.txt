cmake_minimum_required(VERSION 3.22)
project(DeepSystemTests LANGUAGES NONE)
find_program(CARGO_EXECUTABLE cargo REQUIRED)
find_package(Python3 REQUIRED COMPONENTS Interpreter)
enable_testing()
set(app "${CMAKE_CURRENT_SOURCE_DIR}/../../apps/deepsystem")
set(target "${CMAKE_CURRENT_BINARY_DIR}/cargo")
add_test(NAME agent COMMAND "${CARGO_EXECUTABLE}" test --locked
    --manifest-path "${app}/Cargo.toml" --target-dir "${target}")
add_test(NAME writing COMMAND "${Python3_EXECUTABLE}" "${CMAKE_CURRENT_SOURCE_DIR}/check_writing.py"
    "${target}/debug/finn-deepsystem")
add_custom_target(test-client ALL COMMAND "${CARGO_EXECUTABLE}" build --locked
    --manifest-path "${app}/Cargo.toml" --target-dir "${target}" VERBATIM)

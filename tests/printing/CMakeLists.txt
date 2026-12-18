cmake_minimum_required(VERSION 3.22)
project(PrintingTests LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_AUTOMOC ON)
find_package(Qt6 REQUIRED COMPONENTS Concurrent Quick Pdf Svg Test Widgets)
find_package(Cups 2.3 REQUIRED)
find_package(qpdf CONFIG REQUIRED)
set(printing ../../src/printing)
add_executable(test-printing test.cpp ${printing}/document.cpp
    ${printing}/print_controller.cpp ${printing}/printers.cpp)
target_include_directories(test-printing PRIVATE ${printing})
target_link_libraries(test-printing PRIVATE Qt6::Concurrent Qt6::Quick Qt6::Pdf
    Qt6::Svg Qt6::Test Qt6::Widgets Cups::Cups qpdf::libqpdf)
enable_testing()
add_test(NAME printing COMMAND test-printing)
set_tests_properties(printing PROPERTIES ENVIRONMENT
    "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software;CUPS_SERVER=${CMAKE_CURRENT_BINARY_DIR}/missing.sock")

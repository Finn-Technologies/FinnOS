cmake_minimum_required(VERSION 3.22)

include(GNUInstallDirs)
find_package(Qt6 REQUIRED COMPONENTS Concurrent Gui Pdf Qml Quick QuickControls2 Svg Widgets)
find_package(Cups 2.3 REQUIRED)
find_package(qpdf CONFIG REQUIRED)
set(CMAKE_AUTOMOC ON)

# Only document apps and Settings need the print stack. Keep it out of the
# compositor, greeter, recovery image and the general FinnSDK dependency set.
qt_add_library(finnprinting SHARED
    document.cpp document.hpp
    printers.cpp printers.hpp
    print_controller.cpp print_controller.hpp
)
qt_add_qml_module(finnprinting
    URI FinnPrinting
    VERSION 1.0
    RESOURCE_PREFIX /qt/qml
    OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/FinnPrinting"
    NO_PLUGIN
    QML_FILES PrintSheet.qml
)
target_link_libraries(finnprinting PRIVATE
    FinnSDK::FinnUIQml Qt6::Concurrent Qt6::Pdf Qt6::QuickControls2 Qt6::Svg Qt6::Widgets
    Cups::Cups qpdf::libqpdf
)
install(TARGETS finnprinting LIBRARY DESTINATION "${CMAKE_INSTALL_LIBDIR}")

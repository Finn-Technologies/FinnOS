function(finn_desktop_protocol target side)
    find_program(FINN_SCANNER wayland-scanner REQUIRED)
    set(xml "${CMAKE_CURRENT_FUNCTION_LIST_DIR}/finn-desktop-v1.xml")
    set(out "${CMAKE_CURRENT_BINARY_DIR}/finn-desktop-v1")
    add_custom_command(OUTPUT "${out}.h" "${out}.c"
        COMMAND "${FINN_SCANNER}" ${side}-header "${xml}" "${out}.h"
        COMMAND "${FINN_SCANNER}" private-code "${xml}" "${out}.c"
        DEPENDS "${xml}" VERBATIM)
    target_sources(${target} PRIVATE "${out}.c" "${out}.h")
    target_include_directories(${target} PRIVATE "${CMAKE_CURRENT_BINARY_DIR}")
endfunction()

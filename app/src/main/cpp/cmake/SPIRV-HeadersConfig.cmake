# ggml's Vulkan backend asks for SPIRV-Headers with find_package(CONFIG). The
# NDK does not ship that package, so point it at the checkout in third_party.
if(NOT TARGET SPIRV-Headers::SPIRV-Headers)
    add_library(SPIRV-Headers::SPIRV-Headers INTERFACE IMPORTED)
    set_target_properties(SPIRV-Headers::SPIRV-Headers PROPERTIES
        INTERFACE_INCLUDE_DIRECTORIES "${VERBATIM_SPIRV_HEADERS_INCLUDE}")
endif()
set(SPIRV-Headers_FOUND TRUE)

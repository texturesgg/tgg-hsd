# Drop-in CMake package config for prebuilt tgg-hsd C release archives.
#
# Usage:
#   list(APPEND CMAKE_PREFIX_PATH "/path/to/tgg-hsd-c-<target>")
#   find_package(TggHsd REQUIRED)
#   target_link_libraries(my_app PRIVATE TggHsd::static)  # or TggHsd::shared

get_filename_component(_tgg_hsd_root "${CMAKE_CURRENT_LIST_DIR}/../../.." ABSOLUTE)

if(NOT TARGET TggHsd::static)
    if(WIN32 AND MSVC)
        set(_tgg_hsd_static_lib "${_tgg_hsd_root}/lib/tgg_hsd.lib")
    else()
        set(_tgg_hsd_static_lib "${_tgg_hsd_root}/lib/libtgg_hsd.a")
    endif()
    if(EXISTS "${_tgg_hsd_static_lib}")
        add_library(TggHsd::static STATIC IMPORTED)
        set_target_properties(TggHsd::static PROPERTIES
            IMPORTED_LOCATION "${_tgg_hsd_static_lib}"
            INTERFACE_INCLUDE_DIRECTORIES "${_tgg_hsd_root}/include"
            INTERFACE_COMPILE_DEFINITIONS "TGG_HSD_STATIC"
        )
        if(WIN32)
            set_property(TARGET TggHsd::static APPEND PROPERTY INTERFACE_LINK_LIBRARIES ws2_32 userenv bcrypt ntdll)
        else()
            set_property(TARGET TggHsd::static APPEND PROPERTY INTERFACE_LINK_LIBRARIES pthread dl m)
        endif()
    endif()
endif()

if(NOT TARGET TggHsd::shared)
    if(WIN32 AND MSVC)
        set(_tgg_hsd_shared_lib "${_tgg_hsd_root}/lib/tgg_hsd.dll")
        set(_tgg_hsd_import_lib "${_tgg_hsd_root}/lib/tgg_hsd.dll.lib")
    elseif(APPLE)
        set(_tgg_hsd_shared_lib "${_tgg_hsd_root}/lib/libtgg_hsd.dylib")
    else()
        set(_tgg_hsd_shared_lib "${_tgg_hsd_root}/lib/libtgg_hsd.so")
    endif()
    if(EXISTS "${_tgg_hsd_shared_lib}")
        add_library(TggHsd::shared SHARED IMPORTED)
        set_target_properties(TggHsd::shared PROPERTIES
            IMPORTED_LOCATION "${_tgg_hsd_shared_lib}"
            INTERFACE_INCLUDE_DIRECTORIES "${_tgg_hsd_root}/include"
        )
        if(DEFINED _tgg_hsd_import_lib AND EXISTS "${_tgg_hsd_import_lib}")
            set_target_properties(TggHsd::shared PROPERTIES IMPORTED_IMPLIB "${_tgg_hsd_import_lib}")
        endif()
    endif()
endif()

if(NOT TARGET TggHsd::TggHsd)
    if(TARGET TggHsd::static)
        add_library(TggHsd::TggHsd ALIAS TggHsd::static)
    elseif(TARGET TggHsd::shared)
        add_library(TggHsd::TggHsd ALIAS TggHsd::shared)
    endif()
endif()

unset(_tgg_hsd_root)
unset(_tgg_hsd_static_lib)
unset(_tgg_hsd_shared_lib)
unset(_tgg_hsd_import_lib)

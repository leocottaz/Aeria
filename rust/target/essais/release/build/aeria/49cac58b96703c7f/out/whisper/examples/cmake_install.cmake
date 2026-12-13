# Install script for directory: C:/Users/cotta/Documents/Projets/Aeria/third_party/whisper.cpp/examples

# Set the install prefix
if(NOT DEFINED CMAKE_INSTALL_PREFIX)
  set(CMAKE_INSTALL_PREFIX "C:/Program Files (x86)/whisper.cpp")
endif()
string(REGEX REPLACE "/$" "" CMAKE_INSTALL_PREFIX "${CMAKE_INSTALL_PREFIX}")

# Set the install configuration name.
if(NOT DEFINED CMAKE_INSTALL_CONFIG_NAME)
  if(BUILD_TYPE)
    string(REGEX REPLACE "^[^A-Za-z0-9_]+" ""
           CMAKE_INSTALL_CONFIG_NAME "${BUILD_TYPE}")
  else()
    set(CMAKE_INSTALL_CONFIG_NAME "Release")
  endif()
  message(STATUS "Install configuration: \"${CMAKE_INSTALL_CONFIG_NAME}\"")
endif()

# Set the component getting installed.
if(NOT CMAKE_INSTALL_COMPONENT)
  if(COMPONENT)
    message(STATUS "Install component: \"${COMPONENT}\"")
    set(CMAKE_INSTALL_COMPONENT "${COMPONENT}")
  else()
    set(CMAKE_INSTALL_COMPONENT)
  endif()
endif()

# Is this installation the result of a crosscompile?
if(NOT DEFINED CMAKE_CROSSCOMPILING)
  set(CMAKE_CROSSCOMPILING "FALSE")
endif()

# Set path to fallback-tool for dependency-resolution.
if(NOT DEFINED CMAKE_OBJDUMP)
  set(CMAKE_OBJDUMP "C:/msys64/mingw64/bin/objdump.exe")
endif()

if(NOT CMAKE_INSTALL_LOCAL_ONLY)
  # Include the install script for each subdirectory.
  include("C:/Users/cotta/Documents/Projets/Aeria/rust/target/essais/release/build/aeria/49cac58b96703c7f/out/whisper/examples/cli/cmake_install.cmake")
  include("C:/Users/cotta/Documents/Projets/Aeria/rust/target/essais/release/build/aeria/49cac58b96703c7f/out/whisper/examples/bench/cmake_install.cmake")
  include("C:/Users/cotta/Documents/Projets/Aeria/rust/target/essais/release/build/aeria/49cac58b96703c7f/out/whisper/examples/server/cmake_install.cmake")
  include("C:/Users/cotta/Documents/Projets/Aeria/rust/target/essais/release/build/aeria/49cac58b96703c7f/out/whisper/examples/quantize/cmake_install.cmake")
  include("C:/Users/cotta/Documents/Projets/Aeria/rust/target/essais/release/build/aeria/49cac58b96703c7f/out/whisper/examples/vad-speech-segments/cmake_install.cmake")
  include("C:/Users/cotta/Documents/Projets/Aeria/rust/target/essais/release/build/aeria/49cac58b96703c7f/out/whisper/examples/parakeet-cli/cmake_install.cmake")
  include("C:/Users/cotta/Documents/Projets/Aeria/rust/target/essais/release/build/aeria/49cac58b96703c7f/out/whisper/examples/parakeet-quantize/cmake_install.cmake")
  include("C:/Users/cotta/Documents/Projets/Aeria/rust/target/essais/release/build/aeria/49cac58b96703c7f/out/whisper/examples/deprecation-warning/cmake_install.cmake")

endif()

string(REPLACE ";" "\n" CMAKE_INSTALL_MANIFEST_CONTENT
       "${CMAKE_INSTALL_MANIFEST_FILES}")
if(CMAKE_INSTALL_LOCAL_ONLY)
  file(WRITE "C:/Users/cotta/Documents/Projets/Aeria/rust/target/essais/release/build/aeria/49cac58b96703c7f/out/whisper/examples/install_local_manifest.txt"
     "${CMAKE_INSTALL_MANIFEST_CONTENT}")
endif()

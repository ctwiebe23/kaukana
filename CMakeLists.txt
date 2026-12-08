cmake_minimum_required(VERSION 3.24)
project(kaukana LANGUAGES C CXX)
set(CMAKE_CXX_STANDARD 17)
if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()
set(BUILD_SHARED_LIBS OFF)
set(CMAKE_POLICY_VERSION_MINIMUM 3.5)
set(SDLTTF_VENDORED ON)
include(FetchContent)
FetchContent_Declare(SDL3 GIT_REPOSITORY https://github.com/libsdl-org/SDL.git
  GIT_TAG release-3.2.0 FIND_PACKAGE_ARGS CONFIG)
FetchContent_Declare(SDL3_ttf GIT_REPOSITORY https://github.com/libsdl-org/SDL_ttf.git
  GIT_TAG release-3.2.2 FIND_PACKAGE_ARGS CONFIG)
FetchContent_Declare(md4c GIT_REPOSITORY https://github.com/mity/md4c.git
  GIT_TAG release-0.5.2)
FetchContent_MakeAvailable(SDL3 SDL3_ttf md4c)
add_executable(kaukana main.cpp)
target_include_directories(kaukana PRIVATE ${md4c_SOURCE_DIR}/src)
target_link_libraries(kaukana PRIVATE SDL3_ttf::SDL3_ttf SDL3::SDL3 md4c)
add_custom_command(TARGET kaukana POST_BUILD COMMAND ${CMAKE_COMMAND} -E
  copy_directory ${CMAKE_SOURCE_DIR}/fonts $<TARGET_FILE_DIR:kaukana>/fonts)

cmake_minimum_required(VERSION 3.16)
project(opengp150-qt VERSION 0.5.3 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)

find_package(Qt6 REQUIRED COMPONENTS Widgets)

set(OPENGP150_QT_VERSION "0.6.0-hotfix.1" CACHE STRING "Application version string")

file(WRITE "${CMAKE_CURRENT_BINARY_DIR}/opengp150_qt_version.h"
    "#pragma once\n#define OPENGP150_QT_VERSION \"${OPENGP150_QT_VERSION}\"\n")

add_executable(opengp150-qt
    src/main.cpp
    src/MainWindow.cpp
    src/MainWindow.h
)

target_include_directories(opengp150-qt PRIVATE "${CMAKE_CURRENT_BINARY_DIR}")
target_link_libraries(opengp150-qt PRIVATE Qt6::Widgets)

install(TARGETS opengp150-qt RUNTIME DESTINATION bin)
install(FILES packaging/opengp150-qt.desktop DESTINATION share/applications)
install(FILES packaging/99-opengp150.rules DESTINATION lib/udev/rules.d)

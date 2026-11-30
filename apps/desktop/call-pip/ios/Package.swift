// swift-tools-version:5.3

import PackageDescription

let package = Package(
  name: "commy-call-pip",
  platforms: [
    .iOS(.v13)
  ],
  products: [
    .library(name: "commy-call-pip", type: .static, targets: ["commy-call-pip"])
  ],
  dependencies: [
    .package(name: "Tauri", path: "../.tauri/tauri-api")
  ],
  targets: [
    .target(name: "commy-call-pip", dependencies: [.byName(name: "Tauri")], path: "Sources")
  ]
)

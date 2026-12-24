// swift-tools-version: 6.0
import PackageDescription

// The Swift half of Scripts/parity.sh. Its own package so that the app's stays as it is.
let package = Package(
    name: "parity",
    platforms: [.macOS(.v14)],
    dependencies: [.package(name: "ADIFMagic", path: "../..")],
    targets: [
        .executableTarget(
            name: "parity",
            dependencies: [
                .product(name: "ADIFKit", package: "ADIFMagic"),
                .product(name: "POTAKit", package: "ADIFMagic"),
            ],
            path: ".",
            sources: ["main.swift"]
        )
    ]
)

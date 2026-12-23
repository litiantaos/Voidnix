// swift-tools-version: 6.2
import Foundation
import PackageDescription

struct Module: Decodable {
  let id, name: String
  let rust, objc: Bool
}
let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let manifest = try Data(contentsOf: root.appendingPathComponent(".native/modules.json"))
var bridges = [Target]()
let modules: [Target] = try JSONDecoder().decode([Module].self, from: manifest).map { item in
  var dependencies: [Target.Dependency] = ["Launcher"]
  if item.rust { dependencies.append("Bindings") }
  let directory = "extensions/\(item.id)"
  if item.objc {
    let name = item.name + "ObjC"
    bridges.append(
      .target(name: name, path: directory + "/objc", cxxSettings: [.unsafeFlags(["-fobjc-arc"])]))
    dependencies.append(.target(name: name))
  }
  return .target(name: item.name, dependencies: dependencies, path: directory + "/swift")
}
let dependencies: [Target.Dependency] = modules.map { .target(name: $0.name) }
let package = Package(
  name: "VoidnixNative", platforms: [.macOS(.v26)],
  targets: [
    .systemLibrary(name: "voidnix_engineFFI", path: ".native/FFI"),
    .target(name: "Bindings", dependencies: ["voidnix_engineFFI"], path: ".native/Engine"),
    .target(
      name: "Launcher", dependencies: ["Bindings"], path: "src",
      exclude: ["app", "runtime", "ai/rust", "launcher/rust", "platform/macos/rust"],
      sources: ["ui", "launcher/swift", "platform/macos/swift", "ai/swift"]),
    .target(name: "Assembly", dependencies: ["Launcher"] + dependencies, path: ".native/Assembly"),
    .executableTarget(
      name: "NativeLauncher",
      dependencies: ["Assembly", "Launcher", "Bindings"] + dependencies,
      path: "src/app/macos", exclude: ["Info.plist", "Native.entitlements"],
      linkerSettings: [
        .unsafeFlags([
          root.appendingPathComponent("src/app/engine/target/release/libvoidnix_engine.a").path
        ]), .linkedFramework("Security"), .linkedFramework("CoreServices"),
        .linkedFramework("SystemConfiguration"),
      ]),
  ] + modules + bridges
)

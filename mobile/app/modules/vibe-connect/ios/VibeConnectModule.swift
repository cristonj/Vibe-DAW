import Foundation
import ExpoModulesCore

public final class VibeConnectModule: Module {
  public func definition() -> ModuleDefinition {
    Name("VibeConnect")

    AsyncFunction("call") { (request: String) throws -> String in
      let files = FileManager.default
      var dir = try files.url(for: .applicationSupportDirectory, in: .userDomainMask,
                              appropriateFor: nil, create: true)
        .appendingPathComponent("VibeConnect", isDirectory: true)
      let protection: [FileAttributeKey: Any] = [.protectionKey: FileProtectionType.complete]
      try files.createDirectory(at: dir, withIntermediateDirectories: true, attributes: protection)
      try files.setAttributes(protection, ofItemAtPath: dir.path)
      var values = URLResourceValues()
      values.isExcludedFromBackup = true
      try dir.setResourceValues(values)

      guard let result = vibe_call(dir.path, request) else {
        throw CocoaError(.fileReadUnknown)
      }
      defer { vibe_free(result) }
      return String(cString: result)
    }.runOnQueue(DispatchQueue(label: "vibe.connect", qos: .userInitiated, attributes: .concurrent))
  }
}

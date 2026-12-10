// Artifact inspection only. Moon owns every build and producer invocation.
import Darwin
import Foundation
import Security

struct ValidationError: Error, CustomStringConvertible {
    let description: String
    init(_ message: String) { description = message }
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ValidationError(message) }
}

func plist(_ url: URL) throws -> [String: Any] {
    let value = try PropertyListSerialization.propertyList(from: Data(contentsOf: url), format: nil)
    guard let dictionary = value as? [String: Any] else {
        throw ValidationError("Expected a plist dictionary: \(url.lastPathComponent)")
    }
    return dictionary
}

func directConfiguration(_ info: [String: Any], approvedOrigin: String) throws {
    guard let text = info["AppAPIURL"] as? String, text == approvedOrigin,
          let parts = URLComponents(string: text), let host = parts.host, let port = parts.port,
          (1...65535).contains(port), text == "http://\(host):\(port)" else {
        throw ValidationError("AppAPIURL must match the approved HTTP origin with an explicit port")
    }
    let octets = host.split(separator: ".", omittingEmptySubsequences: false)
    try require(octets.count == 4 && octets.allSatisfy { part in
        UInt8(part).map { String($0) == part } == true
    }, "The approved host must be a canonical IPv4 literal")
    try require(!info.keys.contains { key in
        let name = key.lowercased()
        return name.contains("supabase") || name.hasPrefix("appauth") || name == "apppublishablekey"
    }, "Release contains obsolete authentication settings")
    // An allowlist rejects global exceptions, including local networking, media and web content.
    guard let ats = info["NSAppTransportSecurity"] as? [String: Any], Set(ats.keys) == ["NSExceptionDomains"],
          let domains = ats["NSExceptionDomains"] as? [String: Any], Set(domains.keys) == [host],
          let domain = domains[host] as? [String: Any],
          Set(domain.keys) == ["NSExceptionAllowsInsecureHTTPLoads", "NSIncludesSubdomains"],
          let insecure = domain["NSExceptionAllowsInsecureHTTPLoads"] as? NSNumber,
          CFGetTypeID(insecure) == CFBooleanGetTypeID(), insecure.boolValue,
          let subdomains = domain["NSIncludesSubdomains"] as? NSNumber,
          CFGetTypeID(subdomains) == CFBooleanGetTypeID(), !subdomains.boolValue else {
        throw ValidationError("Release requires exactly one host-only HTTP exception and no global allowances")
    }
}

func output(_ tool: String, _ arguments: [String]) throws -> String {
    // Only read-only Apple inspection tools are supported. Never build here.
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/bin/xcrun")
    process.arguments = [tool] + arguments
    let pipe = Pipe()
    process.standardOutput = pipe
    // A file keeps stderr draining independently of stdout without pipe deadlocks.
    let diagnosticURL = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try require(FileManager.default.createFile(atPath: diagnosticURL.path, contents: nil, attributes: [.posixPermissions: 0o600]), "Cannot capture Apple inspection diagnostics")
    defer { try? FileManager.default.removeItem(at: diagnosticURL) }
    let diagnosticFile = try FileHandle(forUpdating: diagnosticURL)
    defer { try? diagnosticFile.close() }
    process.standardError = diagnosticFile
    try process.run()
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    if process.terminationStatus != 0 {
        try diagnosticFile.seek(toOffset: 0)
        let diagnosticData = try diagnosticFile.read(upToCount: 4096) ?? Data()
        var diagnostic = String(decoding: diagnosticData, as: UTF8.self)
        for argument in arguments where argument.hasPrefix("/") {
            diagnostic = diagnostic.replacingOccurrences(of: argument, with: "<artifact>")
        }
        diagnostic = diagnostic.trimmingCharacters(in: .whitespacesAndNewlines)
        throw ValidationError("Apple \(tool) artifact inspection failed (exit \(process.terminationStatus)): \(diagnostic)")
    }
    return String(decoding: data, as: UTF8.self)
}

func child(_ root: URL, _ relative: String) throws -> URL {
    let result = root.appendingPathComponent(relative).standardizedFileURL.resolvingSymlinksInPath()
    let parent = root.standardizedFileURL.resolvingSymlinksInPath().path + "/"
    try require(result.path.hasPrefix(parent), "Artifact path escaped its declared root")
    return result
}

func executable(_ library: URL) throws -> URL {
    if library.pathExtension != "framework" { return library }
    let info = try plist(library.appendingPathComponent("Info.plist"))
    guard let name = info["CFBundleExecutable"] as? String else {
        throw ValidationError("Framework has no CFBundleExecutable")
    }
    return try child(library, name)
}

func platform(_ binary: URL, simulator: Bool) throws {
    // Read the binary's platform, not only its editable XCFramework metadata.
    let commands = try output("otool", ["-l", binary.path])
    let platforms = commands.components(separatedBy: .newlines).compactMap { line -> String? in
        let fields = line.split(whereSeparator: { $0.isWhitespace })
        return fields.count == 2 && fields[0] == "platform" ? String(fields[1]) : nil
    }
    let expected: Set<String> = simulator ? ["7", "IOSSIMULATOR"] : ["2", "IOS"]
    try require(!platforms.isEmpty && platforms.allSatisfy({ expected.contains($0) }), "Binary does not target the declared iOS device or simulator platform")
}

func slices(_ framework: URL, device: Set<String>, simulator: Set<String>) throws {
    let info = try plist(framework.appendingPathComponent("Info.plist"))
    guard let libraries = info["AvailableLibraries"] as? [[String: Any]] else {
        throw ValidationError("Release XCFramework has no AvailableLibraries")
    }
    var coveredDevice = Set<String>()
    var coveredSimulator = Set<String>()
    for library in libraries {
        guard library["SupportedPlatform"] as? String == "ios",
              let identifier = library["LibraryIdentifier"] as? String,
              let path = library["LibraryPath"] as? String,
              let architectures = library["SupportedArchitectures"] as? [String] else {
            throw ValidationError("Release XCFramework has an unexpected platform or malformed slice")
        }
        let variant = library["SupportedPlatformVariant"] as? String
        try require(variant == nil || variant == "simulator", "Unexpected Apple platform variant")
        let binary = try executable(child(try child(framework, identifier), path))
        let actual = Set(try output("lipo", ["-archs", binary.path]).split(whereSeparator: { $0.isWhitespace }).map(String.init))
        try require(actual == Set(architectures), "XCFramework metadata does not match its binary architectures")
        try platform(binary, simulator: variant == "simulator")
        if variant == "simulator" { coveredSimulator.formUnion(actual) }
        else { coveredDevice.formUnion(actual) }
    }
    try require(device.isSubset(of: coveredDevice) && simulator.isSubset(of: coveredSimulator), "Release XCFramework is missing required device or simulator slices")
}

func releaseEntitlements(_ entitlements: [String: Any]) throws {
    for key in ["get-task-allow", "com.apple.security.get-task-allow", "com.apple.security.cs.disable-library-validation", "com.apple.security.cs.allow-dyld-environment-variables"] {
        try require((entitlements[key] as? Bool) != true, "Release has a development entitlement")
    }
}

func signing(_ app: URL, bundleID: String, expected: [String: Any], unsigned: Bool, team: String?) throws -> String {
    try releaseEntitlements(expected)
    var code: SecStaticCode?
    let created = SecStaticCodeCreateWithPath(app as CFURL, [], &code)
    guard created == errSecSuccess, let code else {
        throw ValidationError("Cannot inspect the app's static code signature")
    }
    let valid = SecStaticCodeCheckValidity(code, SecCSFlags(rawValue: kSecCSCheckAllArchitectures | kSecCSStrictValidate), nil)
    if valid == errSecCSUnsigned {
        try require(unsigned, "Release app is unsigned; signed validation requires an authorized signature")
        try require(expected.isEmpty, "Unsigned artifacts cannot prove signed entitlements")
        return "Unsigned artifact validation only; signing and signed entitlements remain unverified."
    }
    try require(valid == errSecSuccess, "Release app has an invalid signature")
    var information: CFDictionary?
    let status = SecCodeCopySigningInformation(code, SecCSFlags(rawValue: kSecCSSigningInformation), &information)
    guard status == errSecSuccess, let info = information as? [String: Any] else {
        throw ValidationError("Cannot read validated signing information")
    }
    let entitlements = info[kSecCodeInfoEntitlementsDict as String] as? [String: Any] ?? [:]
    try releaseEntitlements(entitlements)
    try require(NSDictionary(dictionary: entitlements).isEqual(to: expected), "Resolved signed entitlements differ from the app's explicit expectations")
    let flags = (info[kSecCodeInfoFlags as String] as? NSNumber)?.uint32Value ?? 0
    let adhoc = flags & SecCodeSignatureFlags.adhoc.rawValue != 0
    if unsigned {
        try require(adhoc, "Unsigned validation must not consume a certificate-signed release")
        return "Ad-hoc artifact validation only; authorized release signing remains unverified."
    }
    try require(!adhoc, "Ad-hoc signing does not prove authorized release signing")
    try require(info[kSecCodeInfoIdentifier as String] as? String == bundleID, "Signature identifier differs from the expected bundle")
    try require(team != nil && info[kSecCodeInfoTeamIdentifier as String] as? String == team, "Signature team differs from the app's explicit expected team")
    return "Signed artifact and entitlement validation passed; store acceptance remains unverified."
}

func main() throws {
    var values: [String: [String]] = [:]
    let arguments = Array(CommandLine.arguments.dropFirst())
    try require(arguments.count.isMultiple(of: 2), "Supply named option/value pairs")
    let allowed: Set<String> = ["--app", "--bundle-id", "--framework", "--device-arch", "--simulator-arch", "--expected-entitlements", "--signing-mode", "--team-id", "--forbid-artifact", "--check-config", "--approved-origin"]
    for index in stride(from: 0, to: arguments.count, by: 2) {
        let option = arguments[index]
        try require(allowed.contains(option), "Unknown release validation option")
        values[option, default: []].append(arguments[index + 1])
    }
    func one(_ name: String) throws -> String {
        guard let result = values[name], result.count == 1, !result[0].isEmpty else {
            throw ValidationError("Supply exactly one \(name)")
        }
        return result[0]
    }
    if values["--check-config"] != nil {
        try require(values.count == 2, "Configuration-only validation requires the approved origin and no artifact options")
        try directConfiguration(plist(URL(fileURLWithPath: one("--check-config"))), approvedOrigin: one("--approved-origin"))
        print("Release origin and transport configuration passed; artifacts, slices, signing, and entitlements were not checked.")
        return
    }
    let app = URL(fileURLWithPath: try one("--app")).standardizedFileURL
    let info = try plist(app.appendingPathComponent("Info.plist"))
    try directConfiguration(info, approvedOrigin: one("--approved-origin"))
    let bundleID = try one("--bundle-id")
    try require(info["CFBundleIdentifier"] as? String == bundleID, "Unexpected release bundle identifier")
    try require(info["CFBundleSupportedPlatforms"] as? [String] == ["iPhoneOS"], "Release check requires a device app, not a simulator product")
    try require(!(info["CFBundleExecutable"] as? String ?? "").hasSuffix("Hot"), "Release must not use the hot target")
    let expected = try plist(URL(fileURLWithPath: one("--expected-entitlements")))
    let mode = try one("--signing-mode")
    try require(mode == "unsigned" || mode == "signed", "Signing mode must be unsigned or signed")
    let device = Set(values["--device-arch"] ?? [])
    let simulator = Set(values["--simulator-arch"] ?? [])
    try require(!device.isEmpty && !simulator.isEmpty, "Declare required device and simulator architectures")
    try slices(URL(fileURLWithPath: one("--framework")), device: device, simulator: simulator)
    let additional = values["--forbid-artifact"] ?? []
    try require(additional.allSatisfy({ !$0.isEmpty }), "Forbidden artifact names must not be empty")
    let forbidden = ["InjectionLite", "HotReloading", "injectionIII", ".xcactivitylog", ".env", "persona.json"] + additional
    guard let files = FileManager.default.enumerator(at: app, includingPropertiesForKeys: nil) else {
        throw ValidationError("Cannot enumerate the release app")
    }
    for case let file as URL in files {
        try require(!forbidden.contains(where: { file.lastPathComponent.localizedCaseInsensitiveContains($0) }), "Release contains a forbidden hot/development artifact")
    }
    guard let name = info["CFBundleExecutable"] as? String else {
        throw ValidationError("Release app has no executable")
    }
    let binary = try child(app, name)
    let actual = Set(try output("lipo", ["-archs", binary.path]).split(whereSeparator: { $0.isWhitespace }).map(String.init))
    try require(device.isSubset(of: actual), "Release app is missing required device architectures")
    try platform(binary, simulator: false)
    let linked = try output("otool", ["-L", binary.path])
    try require(!forbidden.contains(where: { linked.localizedCaseInsensitiveContains($0) }), "Release links a forbidden hot/development library")
    let symbols = try output("nm", ["-j", binary.path])
    try require(!forbidden.contains(where: { symbols.localizedCaseInsensitiveContains($0) }), "Release contains hot/development symbols")
    let team = values["--team-id"] == nil ? nil : try one("--team-id")
    if mode == "signed" { try require(team != nil, "Signed validation requires an explicit expected team") }
    print(try signing(app, bundleID: bundleID, expected: expected, unsigned: mode == "unsigned", team: team))
}

do { try main() }
catch {
    FileHandle.standardError.write(Data("Release validation failed: \(error)\n".utf8))
    exit(1)
}

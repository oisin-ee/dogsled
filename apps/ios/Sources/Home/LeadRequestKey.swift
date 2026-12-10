import Security

enum LeadRequestKey {
    static func make() -> [UInt8]? {
        var nonce = [UInt8](repeating: 0, count: 16)
        let status = nonce.withUnsafeMutableBytes { bytes in
            guard let base = bytes.baseAddress else { return errSecParam }
            return SecRandomCopyBytes(kSecRandomDefault, bytes.count, base)
        }
        return status == errSecSuccess ? nonce : nil
    }
}

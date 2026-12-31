// Read the Developer ID identity without importing it into a user's keychain.
import CryptoKit
import Foundation
import Security

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

guard #available(macOS 15, *) else {
    fail("Use macOS 15 or newer for in-memory certificate validation.")
}
guard CommandLine.arguments.count == 2,
      let data = try? Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1])),
      let password = String(data: FileHandle.standardInput.readDataToEndOfFile(), encoding: .utf8),
      !password.isEmpty else { fail("A readable PKCS#12 and password are required.") }

let options = [kSecImportExportPassphrase: password, kSecImportToMemoryOnly: true] as CFDictionary
var imported: CFArray?
guard SecPKCS12Import(data as CFData, options, &imported) == errSecSuccess,
      let items = imported as? [[String: Any]], items.count == 1,
      let identity = items[0][kSecImportItemIdentity as String] else {
    fail("Check the PKCS#12 password. Export one Developer ID Application certificate with its private key.")
}
var leaf: SecCertificate?
var key: SecKey?
guard SecIdentityCopyCertificate(identity as! SecIdentity, &leaf) == errSecSuccess,
      SecIdentityCopyPrivateKey(identity as! SecIdentity, &key) == errSecSuccess,
      let cert = leaf, key != nil else { fail("The PKCS#12 must include the signing key.") }

var trust: SecTrust?
let chain = items[0][kSecImportItemCertChain as String] as? [SecCertificate] ?? [cert]
guard let policy = SecPolicyCreateWithProperties(kSecPolicyAppleCodeSigning, nil),
      SecTrustCreateWithCertificates(chain as CFArray, policy, &trust) == errSecSuccess,
      let check = trust, SecTrustEvaluateWithError(check, nil),
      let name = SecCertificateCopySubjectSummary(cert) as String?,
      name.range(of: #"^Developer ID Application: .+ \([A-Z0-9]{10}\)$"#, options: .regularExpression) != nil else {
    fail("Expected a valid, trusted Developer ID Application certificate.")
}
// codesign accepts the public certificate fingerprint as an unambiguous identity.
let fingerprint = Insecure.SHA1.hash(data: SecCertificateCopyData(cert) as Data)
print(fingerprint.map { String(format: "%02X", $0) }.joined(), name.dropLast().suffix(10))

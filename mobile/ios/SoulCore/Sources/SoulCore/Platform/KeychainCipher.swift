import CryptoKit
import Foundation
import Security

/// Keychain 实现的 `SecretCipher`，对应安卓的 `KeystoreCipher`。
///
/// - 每个 alias 一把 AES-256 密钥（32 字节随机数），存成 Keychain 的通用密码项：
///   `kSecClassGenericPassword`，service 默认 `dev.agentsoul.cipher`，account 是 alias。
/// - 可访问性 `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`：
///   - 开机后第一次解锁之后就能读，后台心跳也要用；
///   - 不进 iCloud 钥匙串，也不会随备份恢复到别的设备。换机后密文解不开，引擎会提示用户重新输入 API Key，和安卓一致。
/// - 加解密用 CryptoKit 的 AES.GCM。密文格式：`0x01 | nonce(12 字节) | 密文 | 认证标签(16 字节)`，
///   后三段就是 `AES.GCM.SealedBox.combined`。
/// - 线程安全：加密和解密用同一把锁串行执行（对话、心跳、自检可能同时调用）。
/// - 绝不记录明文；错误信息里只有 OSStatus 和错误类型名。
public final class KeychainCipher: SecretCipher, @unchecked Sendable {

    /// 默认的 Keychain service。
    public static let defaultService = "dev.agentsoul.cipher"
    /// 引擎存 API Key 用的别名（Rust 侧 `CIPHER_ALIAS`）。
    public static let engineAlias = "agentsoul.secret.v1"

    static let formatVersion: UInt8 = 0x01
    static let nonceLength = 12
    static let tagLength = 16
    static let keyLength = 32

    public let service: String
    public let accessGroup: String?
    private let lock = NSLock()

    /// - Parameters:
    ///   - service: Keychain 项的 service。测试用独立的 service，互不干扰。
    ///   - accessGroup: 要和 App 扩展共用密钥时填共享的 access group，否则留空。
    public init(service: String = KeychainCipher.defaultService, accessGroup: String? = nil) {
        self.service = service
        self.accessGroup = accessGroup
    }

    // MARK: - SecretCipher

    public func encrypt(alias: String, plaintext: Data) throws -> Data {
        lock.lock()
        defer { lock.unlock() }
        let key = try loadKey(alias: alias) ?? createKey(alias: alias)
        do {
            let box = try AES.GCM.seal(plaintext, using: key)
            guard let combined = box.combined else {
                throw CipherError.Failed(detail: "加密结果缺少 nonce")
            }
            var out = Data([Self.formatVersion])
            out.append(combined)
            return out
        } catch let e as CipherError {
            throw e
        } catch {
            throw CipherError.Failed(detail: "加密失败：\(type(of: error))")
        }
    }

    public func decrypt(alias: String, ciphertext: Data) throws -> Data {
        lock.lock()
        defer { lock.unlock() }
        guard ciphertext.count >= 1 + Self.nonceLength + Self.tagLength, ciphertext.first == Self.formatVersion else {
            throw CipherError.Failed(detail: "密文格式不对（长度 \(ciphertext.count)）")
        }
        guard let key = try loadKey(alias: alias) else {
            throw CipherError.KeyUnavailable(detail: "Keychain 里没有这个别名的密钥")
        }
        do {
            let box = try AES.GCM.SealedBox(combined: Data(ciphertext.dropFirst()))
            return try AES.GCM.open(box, using: key)
        } catch CryptoKitError.authenticationFailure {
            throw CipherError.Failed(detail: "认证失败：密文被改动，或者密钥已经换过")
        } catch {
            throw CipherError.Failed(detail: "解密失败：\(type(of: error))")
        }
    }

    // MARK: - 管理

    /// 删掉某个别名的密钥。之后用它加密过的密文都解不开（引擎会提示重新输入）。没有这个别名也算成功。
    public func removeKey(alias: String) throws {
        lock.lock()
        defer { lock.unlock() }
        try delete(baseQuery(alias: alias))
    }

    /// 删掉这个 service 下的全部密钥（「清除数据」和测试收尾用）。
    public func removeAllKeys() throws {
        lock.lock()
        defer { lock.unlock() }
        var q: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
        ]
        if let g = accessGroup { q[kSecAttrAccessGroup as String] = g }
        try delete(q)
    }

    // MARK: - Keychain

    private func baseQuery(alias: String) -> [String: Any] {
        var q: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: alias,
        ]
        if let g = accessGroup { q[kSecAttrAccessGroup as String] = g }
        return q
    }

    /// 读出密钥；没有返回 nil。
    private func loadKey(alias: String) throws -> SymmetricKey? {
        var q = baseQuery(alias: alias)
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        let status = SecItemCopyMatching(q as CFDictionary, &item)
        switch status {
        case errSecSuccess:
            guard let data = item as? Data, data.count == Self.keyLength else {
                // 项在、内容不对：当成密钥已经不可用，让用户重新输入，而不是一直报错
                throw CipherError.KeyUnavailable(detail: "Keychain 里的密钥长度不对")
            }
            return SymmetricKey(data: data)
        case errSecItemNotFound:
            return nil
        default:
            throw Self.failure("读取", status)
        }
    }

    /// 生成并存一把新密钥。别的进程（例如 App 扩展）刚好抢先存了，就用它那把。
    private func createKey(alias: String) throws -> SymmetricKey {
        let key = SymmetricKey(size: .bits256)
        var q = baseQuery(alias: alias)
        q[kSecValueData as String] = key.withUnsafeBytes { Data($0) }
        q[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let status = SecItemAdd(q as CFDictionary, nil)
        switch status {
        case errSecSuccess:
            return key
        case errSecDuplicateItem:
            if let existing = try loadKey(alias: alias) { return existing }
            throw CipherError.Failed(detail: "Keychain 报重复项，但读不出来")
        default:
            throw Self.failure("写入", status)
        }
    }

    private func delete(_ query: [String: Any]) throws {
        let status = SecItemDelete(query as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw Self.failure("删除", status)
        }
    }

    /// OSStatus → CipherError。暂时性的（设备开机后还没解锁过）报 Failed，不报 KeyUnavailable：
    /// KeyUnavailable 会让引擎把 key 标成「需要重新输入」，那是永久失效才该有的结论。
    static func failure(_ action: String, _ status: OSStatus) -> CipherError {
        switch status {
        case errSecInteractionNotAllowed:
            return .Failed(detail: "Keychain \(action)失败：设备开机后还没解锁过（errSecInteractionNotAllowed）")
        case errSecMissingEntitlement:
            return .Failed(detail: "Keychain \(action)失败：缺少 Keychain 权限（errSecMissingEntitlement，-34018）。测试要跑在带 host App 的 target 里")
        default:
            return .Failed(detail: "Keychain \(action)失败：OSStatus \(status)")
        }
    }
}

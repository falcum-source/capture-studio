import Foundation

/// FlutterSocketConnectionFrameReader accepts an HTTP response split into
/// 10 KiB socket writes. Pack only the first chunk and borrow the remaining
/// JPEG bytes directly from Core Image's Data.
struct ScreenPacket {
    static let chunkSize = 10 * 1024
    private let first: Data
    private let rest: Data

    init(jpeg: Data, width: Int, height: Int, orientation: UInt) {
        let header = "HTTP/1.1 200 OK\r\nContent-Length: \(jpeg.count)\r\n" +
            "Buffer-Width: \(width)\r\nBuffer-Height: \(height)\r\nBuffer-Orientation: \(orientation)\r\n\r\n"
        let prefix = min(jpeg.count, Self.chunkSize - header.utf8.count)
        var chunk = Data(capacity: header.utf8.count + prefix)
        chunk.append(contentsOf: header.utf8)
        if prefix == jpeg.count {
            chunk.append(jpeg)
            rest = Data()
        } else {
            chunk.append(jpeg.prefix(prefix))
            rest = jpeg.dropFirst(prefix)
        }
        first = chunk
    }

    var count: Int { first.count + rest.count }

    /// The caller advances only by the actual write count, including short
    /// writes that leave the socket partway through the header.
    func write(from offset: Int, using send: (UnsafePointer<UInt8>, Int) -> Int) -> Int {
        guard offset >= 0, offset < count else { return 0 }
        let data = offset < first.count ? first : rest
        let start = offset < first.count ? offset : offset - first.count
        let length = min(data.count - start, Self.chunkSize)
        return data.withUnsafeBytes { bytes in
            send(bytes.bindMemory(to: UInt8.self).baseAddress! + start, length)
        }
    }
}

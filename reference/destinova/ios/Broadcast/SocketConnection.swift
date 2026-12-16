//
//  SocketConnection.swift
//  Broadcast Extension
//
//  Created by Alex-Dan Bumbu on 22/03/2021.
//  Copyright © 2021 Atlassian Inc. All rights reserved.
//

import Foundation
import OSLog

class SocketConnection: NSObject {
    var didOpen: (() -> Void)?
    var didClose: ((Error?) -> Void)?
    var streamHasSpaceAvailable: (() -> Void)?

    private var outputReady = false
    private let filePath: String
    private var inputStream: InputStream?
    private var outputStream: OutputStream?

    init?(filePath path: String) {
        guard !path.isEmpty else { return nil }
        filePath = path
    }

    func open() -> Bool {
        os_log(.debug, log: broadcastLogger, "open socket connection")

        guard FileManager.default.fileExists(atPath: filePath) else {
            os_log(.debug, log: broadcastLogger, "failure: socket file missing")
            return false
        }
      
        // A failed connect (e.g. a previous broadcast's stale socket) needs a fresh descriptor.
        let fd = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { return false }
        guard connectSocket(fd) else {
            Darwin.close(fd)
            return false
        }

        // Register for openCompleted before opening. The uploader drops every frame
        // until that callback. Keep stream events, writes and teardown on this run loop.
        DispatchQueue.main.async {
            self.setupStreams(fd)
            self.inputStream?.schedule(in: .main, forMode: .common)
            self.outputStream?.schedule(in: .main, forMode: .common)
            self.inputStream?.open()
            self.outputStream?.open()
        }
        return true
    }

    func close() {
        DispatchQueue.main.async { self.closeStreams() }
    }

    private func closeStreams() {
        inputStream?.remove(from: .main, forMode: .common)
        outputStream?.remove(from: .main, forMode: .common)
        inputStream?.delegate = nil
        outputStream?.delegate = nil

        inputStream?.close()
        outputStream?.close()
        
        inputStream = nil
        outputStream = nil
    }

    func writeToStream(buffer: UnsafePointer<UInt8>, maxLength length: Int) -> Int {
        guard let outputStream, outputStream.hasSpaceAvailable else { return 0 }
        return outputStream.write(buffer, maxLength: length)
    }
}

extension SocketConnection: StreamDelegate {

    func stream(_ aStream: Stream, handle eventCode: Stream.Event) {
        guard aStream === inputStream || aStream === outputStream else { return }
        // A writable stream is also evidence of a successful open. Signal readiness
        // just once so later writes cannot admit a frame during JPEG preparation.
        if aStream === outputStream, !outputReady,
           eventCode == .openCompleted || eventCode == .hasSpaceAvailable {
            outputReady = true
            didOpen?()
        }
        switch eventCode {
        case .hasBytesAvailable:
            if aStream == inputStream {
                var buffer: UInt8 = 0
                let numberOfBytesRead = inputStream?.read(&buffer, maxLength: 1)
                if numberOfBytesRead == 0 && aStream.streamStatus == .atEnd {
                    os_log(.debug, log: broadcastLogger, "server socket closed")
                    closeStreams()
                    notifyDidClose(error: nil)
                }
            }
        case .hasSpaceAvailable:
            if aStream == outputStream {
                streamHasSpaceAvailable?()
            }
        case .errorOccurred:
            os_log(.debug, log: broadcastLogger, "client stream error occurred: \(String(describing: aStream.streamError))")
            let error = aStream.streamError
            closeStreams()
            notifyDidClose(error: error)
        case .endEncountered:
            closeStreams()
            notifyDidClose(error: nil)

        default:
            break
        }
    }
}

private extension SocketConnection {
  
    func connectSocket(_ socketHandle: Int32) -> Bool {
        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        addr.sun_len = UInt8(MemoryLayout<sockaddr_un>.size)
        let path = filePath.utf8CString
        guard path.count <= MemoryLayout.size(ofValue: addr.sun_path) else {
            os_log(.error, log: broadcastLogger, "Socket path too long")
            return false
        }
        withUnsafeMutableBytes(of: &addr.sun_path) { bytes in
            bytes.copyBytes(from: path.map { UInt8(bitPattern: $0) })
        }

        let status = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.connect(socketHandle, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }

        guard status == noErr else {
            os_log(.debug, log: broadcastLogger, "failure: \(status)")
            return false
        }
        
        return true
    }

    func setupStreams(_ socketHandle: Int32) {
        var readStream: Unmanaged<CFReadStream>?
        var writeStream: Unmanaged<CFWriteStream>?

        CFStreamCreatePairWithSocket(kCFAllocatorDefault, socketHandle, &readStream, &writeStream)

        inputStream = readStream?.takeRetainedValue()
        inputStream?.delegate = self
        inputStream?.setProperty(kCFBooleanTrue, forKey: Stream.PropertyKey(kCFStreamPropertyShouldCloseNativeSocket as String))

        outputStream = writeStream?.takeRetainedValue()
        outputStream?.delegate = self
        outputStream?.setProperty(kCFBooleanTrue, forKey: Stream.PropertyKey(kCFStreamPropertyShouldCloseNativeSocket as String))
    }

    func notifyDidClose(error: Error?) {
        if didClose != nil {
            didClose?(error)
        }
    }
}

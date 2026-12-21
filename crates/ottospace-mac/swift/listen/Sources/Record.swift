// A task's recording of a pane (`mp4.rs`): frames into an H.264 mp4 by AVAssetWriter, each at its
// own time; the last held until the close. Frames are a terminal's rows as ottospace draws them
// (RGBA), or a web page's own buffer (Chromium's paint, copied): nothing on screen is captured.

import AVFoundation
import CoreVideo
import Foundation
import VideoToolbox

final class Recorder {
    let writer: AVAssetWriter
    let input: AVAssetWriterInput
    let adaptor: AVAssetWriterInputPixelBufferAdaptor
    let width: Int
    let height: Int
    var last = CMTime.invalid
    var held: CVPixelBuffer?
    /// Scales a page's buffer into the video's size, letterboxed: made at its first.
    var transfer: VTPixelTransferSession?

    init?(url: URL, width: Int, height: Int) {
        guard let writer = try? AVAssetWriter(outputURL: url, fileType: .mp4) else { return nil }
        let settings: [String: Any] = [
            AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: width, AVVideoHeightKey: height,
        ]
        let input = AVAssetWriterInput(mediaType: .video, outputSettings: settings)
        input.expectsMediaDataInRealTime = true
        let attributes: [String: Any] = [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
            kCVPixelBufferWidthKey as String: width, kCVPixelBufferHeightKey as String: height,
        ]
        let adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: attributes)
        guard writer.canAdd(input) else { return nil }
        writer.add(input)
        guard writer.startWriting() else { return nil }
        writer.startSession(atSourceTime: .zero)
        (self.writer, self.input, self.adaptor, self.width, self.height) = (writer, input, adaptor, width, height)
    }

    /// A buffer of the video's size, from the writer's pool.
    func fresh() -> CVPixelBuffer? {
        guard let pool = adaptor.pixelBufferPool else { return nil }
        var made: CVPixelBuffer?
        guard CVPixelBufferPoolCreatePixelBuffer(nil, pool, &made) == kCVReturnSuccess else { return nil }
        return made
    }

    /// `buffer` shown from `ms`; a time not after the last is dropped.
    func append(_ buffer: CVPixelBuffer, _ ms: Int64) -> Bool {
        let time = CMTime(value: ms, timescale: 1000)
        if last.isValid && time <= last { return true }
        // Real time: the encoder takes a frame within a few ms; a second at most.
        var waited = 0
        while !input.isReadyForMoreMediaData && waited < 200 {
            usleep(5000)
            waited += 1
        }
        guard input.isReadyForMoreMediaData, adaptor.append(buffer, withPresentationTime: time) else { return false }
        (last, held) = (time, buffer)
        return true
    }
}

/// A new mp4 at `path`, `width`×`height` (even): null if it cannot be written.
@_cdecl("ottospace_rec_open")
public func ottospace_rec_open(_ path: UnsafePointer<CChar>, _ width: Int, _ height: Int) -> UnsafeMutableRawPointer? {
    let url = URL(fileURLWithPath: String(cString: path))
    guard let recorder = Recorder(url: url, width: width, height: height) else { return nil }
    return Unmanaged.passRetained(recorder).toOpaque()
}

/// One frame: `width`×`height` RGBA rows of `stride` bytes, shown from `ms`.
@_cdecl("ottospace_rec_frame")
public func ottospace_rec_frame(
    _ handle: UnsafeMutableRawPointer, _ rgba: UnsafePointer<UInt8>, _ stride: Int, _ ms: Int64
) -> Bool {
    let recorder = Unmanaged<Recorder>.fromOpaque(handle).takeUnretainedValue()
    guard let buffer = recorder.fresh() else { return false }
    CVPixelBufferLockBaseAddress(buffer, [])
    defer { CVPixelBufferUnlockBaseAddress(buffer, []) }
    guard let base = CVPixelBufferGetBaseAddress(buffer)?.assumingMemoryBound(to: UInt8.self) else { return false }
    let out = CVPixelBufferGetBytesPerRow(buffer)
    // RGBA to BGRA, row by row.
    for row in 0..<recorder.height {
        let from = rgba + row * stride
        let to = base + row * out
        for x in 0..<recorder.width {
            to[x * 4] = from[x * 4 + 2]
            to[x * 4 + 1] = from[x * 4 + 1]
            to[x * 4 + 2] = from[x * 4]
            to[x * 4 + 3] = 255
        }
    }
    return recorder.append(buffer, ms)
}

/// One frame: `source` (a CVPixelBuffer, BGRA, any size) fitted into the video, letterboxed,
/// shown from `ms`.
@_cdecl("ottospace_rec_buffer")
public func ottospace_rec_buffer(_ handle: UnsafeMutableRawPointer, _ source: UnsafeMutableRawPointer, _ ms: Int64) -> Bool {
    let recorder = Unmanaged<Recorder>.fromOpaque(handle).takeUnretainedValue()
    let from = Unmanaged<CVPixelBuffer>.fromOpaque(source).takeUnretainedValue()
    if recorder.transfer == nil {
        var made: VTPixelTransferSession?
        guard VTPixelTransferSessionCreate(allocator: nil, pixelTransferSessionOut: &made) == noErr, let session = made else {
            return false
        }
        VTSessionSetProperty(session, key: kVTPixelTransferPropertyKey_ScalingMode, value: kVTScalingMode_Letterbox)
        recorder.transfer = session
    }
    guard let session = recorder.transfer, let buffer = recorder.fresh() else { return false }
    guard VTPixelTransferSessionTransferImage(session, from: from, to: buffer) == noErr else { return false }
    return recorder.append(buffer, ms)
}

/// Holds the last frame until `ms`, then finishes the file; frees the handle. Whether it is whole.
@_cdecl("ottospace_rec_close")
public func ottospace_rec_close(_ handle: UnsafeMutableRawPointer, _ ms: Int64) -> Bool {
    let recorder = Unmanaged<Recorder>.fromOpaque(handle).takeRetainedValue()
    if let held = recorder.held {
        _ = recorder.append(held, ms)
    }
    recorder.input.markAsFinished()
    let done = DispatchSemaphore(value: 0)
    recorder.writer.finishWriting { done.signal() }
    done.wait()
    return recorder.writer.status == .completed
}

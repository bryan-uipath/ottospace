// A video Chromium's open build cannot decode (`playable.rs`): macOS decodes it (H.264, HEVC,
// ProRes), frame by frame as NV12 in BT.709, its sound as Opus packets at 48 kHz.

import AVFoundation
import CoreVideo
import Foundation

final class Player {
    let reader: AVAssetReader
    let video: AVAssetReaderOutput
    let sound: AVAssetReaderOutput?
    let opus: Opus?
    let seconds: Double
    let width: Int
    let height: Int
    /// The frame given and not yet done with: locked.
    var frame: CVPixelBuffer?
    /// Opus packets made and not yet taken; the sound is at its end.
    var packets: [Data] = []
    var ended = false
    /// The widest and longest video converted: pixels, and seconds (a day).
    static let widest: CGFloat = 16384
    static let longest: Double = 86400

    /// nil: no video track macOS decodes, or one Chromium decodes itself.
    init?(url: URL, most: Int) {
        // A movie may name other files for its media: none is read.
        let alone = AVAssetReferenceRestrictions.forbidAll.rawValue
        let asset = AVURLAsset(url: url, options: [AVURLAssetReferenceRestrictionsKey: alone])
        guard let track = Player.first(asset, .video), let reader = try? AVAssetReader(asset: asset) else { return nil }
        let codec = (track.formatDescriptions as? [CMFormatDescription])?.first.map { CMFormatDescriptionGetMediaSubType($0) }
        let own: [FourCharCode] = [kCMVideoCodecType_VP9, kCMVideoCodecType_AV1]
        guard let codec, !own.contains(codec) else { return nil }
        // A phone's video is kept on its side, with a turn to draw it by.
        let turned = CGRect(origin: .zero, size: track.naturalSize).applying(track.preferredTransform)
        // What the file says of itself may be anything; a number too large for an Int ends the app.
        guard (1...Player.widest).contains(turned.width), (1...Player.widest).contains(turned.height) else { return nil }
        let scale = min(1, Double(most) / max(turned.width, turned.height, 1))
        width = max(2, Int(turned.width * scale) & ~1)
        height = max(2, Int(turned.height * scale) & ~1)
        var settings: [String: Any] = [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            AVVideoColorPropertiesKey: [
                AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2,
                AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
                AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2,
            ],
        ]
        if track.preferredTransform.isIdentity {
            settings[kCVPixelBufferWidthKey as String] = width
            settings[kCVPixelBufferHeightKey as String] = height
            video = AVAssetReaderTrackOutput(track: track, outputSettings: settings)
        } else {
            let turn = AVMutableVideoComposition(propertiesOf: asset)
            let whole = AVMutableVideoCompositionInstruction()
            whole.timeRange = CMTimeRange(start: .zero, duration: asset.duration)
            let layer = AVMutableVideoCompositionLayerInstruction(assetTrack: track)
            let move = track.preferredTransform
                .concatenating(CGAffineTransform(translationX: -turned.minX, y: -turned.minY))
                .concatenating(CGAffineTransform(scaleX: scale, y: scale))
            layer.setTransform(move, at: .zero)
            whole.layerInstructions = [layer]
            turn.instructions = [whole]
            turn.renderSize = CGSize(width: width, height: height)
            turn.sourceTrackIDForFrameTiming = track.trackID
            let output = AVAssetReaderVideoCompositionOutput(videoTracks: [track], videoSettings: settings)
            output.videoComposition = turn
            video = output
        }
        video.alwaysCopiesSampleData = false
        guard reader.canAdd(video) else { return nil }
        reader.add(video)
        var (sound, opus): (AVAssetReaderOutput?, Opus?) = (nil, nil)
        if let track = Player.first(asset, .audio), let made = Opus() {
            let output = AVAssetReaderTrackOutput(track: track, outputSettings: Opus.pcm)
            if reader.canAdd(output) {
                reader.add(output)
                (sound, opus) = (output, made)
            }
        }
        (self.reader, self.sound, self.opus, self.seconds) = (reader, sound, opus, asset.duration.seconds)
        guard (0...Player.longest).contains(seconds) else { return nil }
    }

    /// The asset's first track of `kind`, waited for (called off the main thread).
    static func first(_ asset: AVAsset, _ kind: AVMediaType) -> AVAssetTrack? {
        let done = DispatchSemaphore(value: 0)
        var found: AVAssetTrack?
        asset.loadTracks(withMediaType: kind) { tracks, _ in
            found = tracks?.first
            done.signal()
        }
        done.wait()
        return found
    }

    /// The next frame and its time in ms; nil at the end. The reading starts with the first: one waiting its turn decodes nothing.
    func next() -> (CVPixelBuffer, Int64)? {
        if reader.status == .unknown && !reader.startReading() { return nil }
        while let sample = video.copyNextSampleBuffer() {
            let at = CMSampleBufferGetPresentationTimeStamp(sample).seconds
            guard let image = CMSampleBufferGetImageBuffer(sample), (0...Player.longest).contains(at) else { continue }
            return (image, Int64((at * 1000).rounded()))
        }
        return nil
    }

    func done() {
        if let frame { CVPixelBufferUnlockBaseAddress(frame, .readOnly) }
        frame = nil
    }

    /// The next Opus packet, 20 ms of sound; nil at the end.
    func packet() -> Data? {
        guard let sound, let opus else { return nil }
        while packets.isEmpty && !ended {
            if opus.gap > 0 {
                packets = opus.quiet()
            } else if let sample = sound.copyNextSampleBuffer() {
                packets = opus.add(sample)
            } else {
                packets = opus.end()
                ended = true
            }
        }
        return packets.isEmpty ? nil : packets.removeFirst()
    }
}

/// 48 kHz stereo floats into Opus packets, by macOS's own encoder.
final class Opus {
    static let pcm: [String: Any] = [
        AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 48000, AVNumberOfChannelsKey: 2,
        AVLinearPCMBitDepthKey: 32, AVLinearPCMIsFloatKey: true, AVLinearPCMIsNonInterleaved: false,
        AVLinearPCMIsBigEndianKey: false,
    ]
    /// Frames a packet: 20 ms.
    static let span = 960
    let converter: AVAudioConverter
    let from: AVAudioFormat
    let to: AVAudioFormat
    /// Samples not yet a whole packet's, and the frames taken so far.
    var rest: [Float] = []
    var taken = 0
    /// Frames of silence due before `held`, the sound after them.
    var gap = 0
    var held: [Float] = []

    init?() {
        var opus = AudioStreamBasicDescription(
            mSampleRate: 48000, mFormatID: kAudioFormatOpus, mFormatFlags: 0, mBytesPerPacket: 0,
            mFramesPerPacket: UInt32(Opus.span), mBytesPerFrame: 0, mChannelsPerFrame: 2, mBitsPerChannel: 0, mReserved: 0)
        guard let from = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 48000, channels: 2, interleaved: true),
            let to = AVAudioFormat(streamDescription: &opus), let converter = AVAudioConverter(from: from, to: to)
        else { return nil }
        converter.bitRate = 128_000
        (self.from, self.to, self.converter) = (from, to, converter)
    }

    func add(_ sample: CMSampleBuffer) -> [Data] {
        guard let block = CMSampleBufferGetDataBuffer(sample) else { return [] }
        var samples = [Float](repeating: 0, count: CMBlockBufferGetDataLength(block) / 4)
        let size = samples.count * 4
        guard CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: size, destination: &samples) == noErr else { return [] }
        // Sound that starts late, or a gap in it: silence, so it stays with the picture.
        let at = CMSampleBufferGetPresentationTimeStamp(sample).seconds
        let late = (0...Player.longest).contains(at) ? Int(at * 48000) - taken : 0
        taken += samples.count / 2
        if late > Opus.span / 2 {
            (gap, held) = (late, samples)
            taken += late
            return []
        }
        rest.append(contentsOf: samples)
        return whole()
    }

    /// A second of the silence due at most: a long gap is never held whole.
    func quiet() -> [Data] {
        let frames = min(gap, 48000)
        rest.append(contentsOf: repeatElement(0, count: frames * 2))
        gap -= frames
        if gap == 0 {
            rest.append(contentsOf: held)
            held = []
        }
        return whole()
    }

    /// The last packets: what is left, filled with silence, and what the encoder still holds.
    func end() -> [Data] {
        let over = rest.count % (Opus.span * 2)
        if over > 0 { rest.append(contentsOf: repeatElement(0, count: Opus.span * 2 - over)) }
        return whole(last: true)
    }

    private func whole(last: Bool = false) -> [Data] {
        let frames = rest.count / 2 / Opus.span * Opus.span
        guard frames > 0 || last, let pcm = AVAudioPCMBuffer(pcmFormat: from, frameCapacity: AVAudioFrameCount(max(frames, 1))),
            let into = pcm.floatChannelData?[0]
        else { return [] }
        pcm.frameLength = AVAudioFrameCount(frames)
        rest.withUnsafeBufferPointer { if let all = $0.baseAddress { into.update(from: all, count: frames * 2) } }
        rest.removeFirst(frames * 2)
        var (given, made) = (frames == 0, [Data]())
        while true {
            let out = AVAudioCompressedBuffer(format: to, packetCapacity: 64, maximumPacketSize: max(converter.maximumOutputPacketSize, 1500))
            let status = converter.convert(to: out, error: nil) { _, state in
                state.pointee = given ? (last ? .endOfStream : .noDataNow) : .haveData
                defer { given = true }
                return given ? nil : pcm
            }
            if let sizes = out.packetDescriptions {
                for i in 0..<Int(out.packetCount) {
                    made.append(Data(bytes: out.data + Int(sizes[i].mStartOffset), count: Int(sizes[i].mDataByteSize)))
                }
            }
            if status != .haveData { return made }
        }
    }
}

/// Opens the video at `path`, its longer side at most `most` pixels: null if it is none macOS
/// decodes, or one Chromium decodes itself. `out`: width, height, ms, has sound, Opus's lead-in in samples.
@_cdecl("ottospace_play_open")
public func ottospace_play_open(_ path: UnsafePointer<CChar>, _ most: Int, _ out: UnsafeMutablePointer<Int64>) -> UnsafeMutableRawPointer? {
    guard let player = Player(url: URL(fileURLWithPath: String(cString: path)), most: most) else { return nil }
    out[0] = Int64(player.width)
    out[1] = Int64(player.height)
    out[2] = Int64(player.seconds * 1000)
    out[3] = player.sound == nil ? 0 : 1
    out[4] = Int64(player.opus?.converter.primeInfo.leadingFrames ?? 0)
    return Unmanaged.passRetained(player).toOpaque()
}

/// The next frame, NV12, locked until `ottospace_play_done`: `planes` its luma and chroma, `out`
/// their strides and its ms. 1; 0 at the end; -1 if the reading failed.
@_cdecl("ottospace_play_frame")
public func ottospace_play_frame(
    _ handle: UnsafeMutableRawPointer, _ planes: UnsafeMutablePointer<UnsafeMutableRawPointer?>, _ out: UnsafeMutablePointer<Int64>
) -> Int32 {
    let player = Unmanaged<Player>.fromOpaque(handle).takeUnretainedValue()
    guard let (image, ms) = player.next() else { return player.reader.status == .failed ? -1 : 0 }
    guard CVPixelBufferGetPlaneCount(image) == 2, CVPixelBufferGetWidth(image) == player.width,
        CVPixelBufferGetHeight(image) == player.height, CVPixelBufferLockBaseAddress(image, .readOnly) == kCVReturnSuccess
    else { return -1 }
    player.frame = image
    for plane in 0..<2 {
        planes[plane] = CVPixelBufferGetBaseAddressOfPlane(image, plane)
        out[plane] = Int64(CVPixelBufferGetBytesPerRowOfPlane(image, plane))
    }
    out[2] = ms
    return 1
}

/// The frame last given is no longer read.
@_cdecl("ottospace_play_done")
public func ottospace_play_done(_ handle: UnsafeMutableRawPointer) {
    Unmanaged<Player>.fromOpaque(handle).takeUnretainedValue().done()
}

/// The next Opus packet into `into` (`most` bytes): its length, 0 at the end.
@_cdecl("ottospace_play_sound")
public func ottospace_play_sound(_ handle: UnsafeMutableRawPointer, _ into: UnsafeMutablePointer<UInt8>, _ most: Int) -> Int {
    let player = Unmanaged<Player>.fromOpaque(handle).takeUnretainedValue()
    guard let packet = player.packet(), packet.count <= most else { return 0 }
    packet.copyBytes(to: into, count: packet.count)
    return packet.count
}

@_cdecl("ottospace_play_close")
public func ottospace_play_close(_ handle: UnsafeMutableRawPointer) {
    let player = Unmanaged<Player>.fromOpaque(handle).takeRetainedValue()
    player.done()
    player.reader.cancelReading()
}

import AVFoundation
import os

final class MicFramer: @unchecked Sendable {
    static let frame = 480

    private let converter: AVAudioConverter
    private let made: AVAudioFormat
    private let send: @Sendable ([Int16]) -> Void
    private var pending: [Int16] = []

    init?(from: AVAudioFormat, send: @escaping @Sendable ([Int16]) -> Void) {
        guard from.sampleRate > 0, from.channelCount > 0,
              let made = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: Speakers.rate, channels: 1, interleaved: true),
              let converter = AVAudioConverter(from: from, to: made) else { return nil }
        self.converter = converter
        self.made = made
        self.send = send
    }

    func take(_ buffer: AVAudioPCMBuffer) {
        let room = AVAudioFrameCount(Double(buffer.frameLength) * made.sampleRate / buffer.format.sampleRate) + 64
        guard let out = AVAudioPCMBuffer(pcmFormat: made, frameCapacity: room) else { return }
        var given = false
        var problem: NSError?
        let status = converter.convert(to: out, error: &problem) { _, state in
            if given {
                state.pointee = .noDataNow
                return nil
            }
            given = true
            state.pointee = .haveData
            return buffer
        }
        guard status != .error, let samples = out.int16ChannelData?[0] else { return }
        pending.append(contentsOf: UnsafeBufferPointer(start: samples, count: Int(out.frameLength)))
        while pending.count >= MicFramer.frame {
            send(Array(pending.prefix(MicFramer.frame)))
            pending.removeFirst(MicFramer.frame)
        }
    }
}

final class Speakers: @unchecked Sendable {
    static let rate = 48_000.0
    static let startAfter = 2_880
    static let mostQueued = 14_400

    private struct Queue {
        var samples: [Int16] = []
        var head = 0
        var playing = false

        mutating func add(_ pcm: [Int16]) {
            samples.append(contentsOf: pcm)
            let queued = samples.count - head
            if queued > Speakers.mostQueued { head += queued - Speakers.mostQueued }
            if head > Int(Speakers.rate) {
                samples.removeFirst(head)
                head = 0
            }
        }

        mutating func fill(_ out: UnsafeMutablePointer<Float>, _ count: Int) {
            if !playing && samples.count - head < Speakers.startAfter {
                out.update(repeating: 0, count: count)
                return
            }
            playing = true
            for i in 0..<count {
                if head >= samples.count {
                    playing = false
                    (out + i).update(repeating: 0, count: count - i)
                    return
                }
                out[i] = Float(samples[head]) / 32_768
                head += 1
            }
        }
    }

    private let log = Logger(subsystem: "chat.commy.tv", category: "voice")
    private let heard = OSAllocatedUnfairLock(initialState: 0)
    private let hushed = OSAllocatedUnfairLock(initialState: false)

    func hush(_ on: Bool) {
        hushed.withLock { $0 = on }
        if on { queues.withLockUnchecked { $0.removeAll() } }
    }
    private let engine = AVAudioEngine()
    private let format = AVAudioFormat(standardFormatWithSampleRate: Speakers.rate, channels: 1)!
    private let queues = OSAllocatedUnfairLock<[String: Queue]>(initialState: [:])
    private let nodesLock = NSLock()
    private var nodes: [String: AVAudioSourceNode] = [:]
    private let micLock = NSLock()
    private let micQueue = DispatchQueue(label: "chat.commy.tv.mic")
    private var micSend: (@Sendable ([Int16]) -> Void)?
    private var changes: NSObjectProtocol?
    var micLost: (@Sendable () -> Void)?

    var micOn: Bool { micLock.withLock { micSend != nil } }

    var micName: String? {
        AVAudioSession.sharedInstance().currentRoute.inputs.first?.portName
    }

    var micShowing: Bool {
        AVAudioSession.sharedInstance().isInputAvailable
    }

    func startMic(_ send: @escaping @Sendable ([Int16]) -> Void) async -> Bool {
        await withCheckedContinuation { answer in
            micQueue.async { answer.resume(returning: self.beginMic(send)) }
        }
    }

    private func beginMic(_ send: @escaping @Sendable ([Int16]) -> Void) -> Bool {
        micLock.withLock { micSend = send }
        if changes == nil {
            changes = NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil) { [weak self] _ in
                guard let self else { return }
                micQueue.async { self.engineChanged() }
            }
        }
        if openMic() { return true }
        endMic()
        return false
    }

    private func hasInput(_ session: AVAudioSession) -> Bool {
        session.isInputAvailable && !session.currentRoute.inputs.isEmpty && session.inputNumberOfChannels > 0 && session.sampleRate > 0
    }

    private func openMic() -> Bool {
        guard let send = micLock.withLock({ micSend }) else { return false }
        let session = AVAudioSession.sharedInstance()
        do {
            try session.setCategory(.playAndRecord, mode: .voiceChat, options: [])
            try session.setActive(true)
            let offered = session.availableInputs ?? []
            log.info("microphones offered \(offered.map(\.portName).joined(separator: ", "), privacy: .public), in use \(session.currentRoute.inputs.map(\.portName).joined(separator: ", "), privacy: .public)")
            if session.currentRoute.inputs.isEmpty, let pick = offered.first(where: { $0.portType == .continuityMicrophone }) ?? offered.first {
                do {
                    try session.setPreferredInput(pick)
                } catch {
                    log.error("could not pick \(pick.portName, privacy: .public): \(error.localizedDescription, privacy: .public)")
                }
            }
            guard session.isInputAvailable else {
                log.error("no microphone to use")
                return false
            }
            engine.stop()
            let input = engine.inputNode
            let raw = input.inputFormat(forBus: 0)
            guard raw.sampleRate > 0, raw.channelCount > 0 else {
                log.error("the microphone has no sound format")
                return false
            }
            input.removeTap(onBus: 0)
            do {
                try input.setVoiceProcessingEnabled(true)
            } catch {
                log.error("no echo removal: \(error.localizedDescription, privacy: .public)")
            }
            let heard = input.outputFormat(forBus: 0)
            guard let framer = MicFramer(from: heard, send: send) else {
                log.error("the microphone gives no sound format")
                return false
            }
            input.installTap(onBus: 0, bufferSize: 1024, format: heard) { buffer, _ in framer.take(buffer) }
            _ = engine.mainMixerNode
            engine.prepare()
            try engine.start()
            log.info("mic on, \(heard.sampleRate, privacy: .public) Hz, \(heard.channelCount, privacy: .public) channels")
            return true
        } catch {
            log.error("mic failed \(error.localizedDescription, privacy: .public)")
            return false
        }
    }

    func stopMic() {
        micQueue.async { self.endMic() }
    }

    private func endMic() {
        let was = micLock.withLock {
            defer { micSend = nil }
            return micSend != nil
        }
        guard was else { return }
        engine.stop()
        if hasInput(AVAudioSession.sharedInstance()) {
            engine.inputNode.removeTap(onBus: 0)
            try? engine.inputNode.setVoiceProcessingEnabled(false)
        }
        log.info("mic off")
        start()
    }

    private func engineChanged() {
        guard micOn else {
            if !nodesLock.withLock({ nodes.isEmpty }) { start() }
            return
        }
        if openMic() { return }
        log.info("the microphone went away")
        endMic()
        micLost?()
    }

    func start() {
        guard !micOn else {
            if !engine.isRunning { try? engine.start() }
            return
        }
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.playback, mode: .spokenAudio)
        try? session.setActive(true)
        _ = engine.mainMixerNode
        if !engine.isRunning {
            do {
                try engine.start()
                log.info("speakers on")
            } catch {
                log.error("speakers failed \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    func stop() {
        let gone = nodesLock.withLock {
            defer { nodes.removeAll() }
            return Array(nodes.values)
        }
        for node in gone { engine.detach(node) }
        queues.withLockUnchecked { $0.removeAll() }
        if micOn { return }
        engine.stop()
    }

    func play(peer: String, pcm: [Int16]) {
        if hushed.withLock({ $0 }) { return }
        if !engine.isRunning { start() }
        let known = queues.withLockUnchecked { queues in
            let known = queues[peer] != nil
            queues[peer, default: Queue()].add(pcm)
            return known
        }
        if !known {
            log.info("voice from \(peer, privacy: .public) started")
            attach(peer)
        }
        let frames = heard.withLock { count in
            count += 1
            return count
        }
        if frames % 500 == 0 { log.info("voice frames heard \(frames, privacy: .public)") }
    }

    private func attach(_ peer: String) {
        let node = AVAudioSourceNode(format: format) { [queues] _, _, frameCount, buffers in
            let list = UnsafeMutableAudioBufferListPointer(buffers)
            guard let data = list.first?.mData else { return noErr }
            let out = data.assumingMemoryBound(to: Float.self)
            let count = Int(frameCount)
            queues.withLockUnchecked { queues in
                if queues[peer] == nil {
                    out.update(repeating: 0, count: count)
                } else {
                    queues[peer]!.fill(out, count)
                }
            }
            return noErr
        }
        nodesLock.withLock { nodes[peer] = node }
        engine.attach(node)
        engine.connect(node, to: engine.mainMixerNode, format: format)
    }
}

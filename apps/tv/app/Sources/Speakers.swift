import AVFoundation
import os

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
    private let engine = AVAudioEngine()
    private let format = AVAudioFormat(standardFormatWithSampleRate: Speakers.rate, channels: 1)!
    private let queues = OSAllocatedUnfairLock<[String: Queue]>(initialState: [:])
    private let nodesLock = NSLock()
    private var nodes: [String: AVAudioSourceNode] = [:]

    func start() {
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
        engine.stop()
    }

    func play(peer: String, pcm: [Int16]) {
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

import AVFoundation
import AVKit
import CoreImage
import ImageIO
import Tauri
import UIKit
import WebKit

class UpdateRequest: Decodable {
  let armed: Bool
  let partnerName: String
  let partnerCamera: Bool
  let ownCamera: Bool
}

class FacingRequest: Decodable {
  let facing: String
}

typealias OwnFrameSink = @convention(c) (UnsafePointer<UInt8>?, Int, UInt32, UInt32) -> Void

protocol PartnerFrames: AnyObject {
  func partnerFrame(_ data: Data)
}

enum CallHub {
  static var sink: OwnFrameSink?
  static weak var window: PartnerFrames?
}

@_cdecl("commy_call_pip_set_sink")
func commyCallPipSetSink(_ sink: OwnFrameSink) {
  CallHub.sink = sink
}

@_cdecl("commy_call_pip_partner_frame")
func commyCallPipPartnerFrame(_ bytes: UnsafePointer<UInt8>?, _ len: Int) {
  guard let bytes = bytes, len > 0, let window = CallHub.window else { return }
  window.partnerFrame(Data(bytes: bytes, count: len))
}

class CallPipPlugin: Plugin {
  private weak var webview: WKWebView?
  private var window: AnyObject?
  private var position: AVCaptureDevice.Position = .front
  private var last: UpdateRequest?

  @objc public override func load(webview: WKWebView) {
    self.webview = webview
    NotificationCenter.default.addObserver(self, selector: #selector(returning), name: UIApplication.didBecomeActiveNotification, object: nil)
  }

  @objc public func update(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(UpdateRequest.self)
    DispatchQueue.main.async {
      self.last = args
      self.apply(args)
      invoke.resolve()
    }
  }

  @objc public func facing(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(FacingRequest.self)
    DispatchQueue.main.async {
      self.position = args.facing == "environment" ? .back : .front
      if let last = self.last {
        self.apply(last)
      }
      invoke.resolve()
    }
  }

  private func apply(_ args: UpdateRequest) {
    guard #available(iOS 15.0, *) else { return }
    guard args.armed else {
      (window as? CallWindow)?.close()
      window = nil
      return
    }
    let current: CallWindow
    if let open = window as? CallWindow {
      current = open
    } else {
      guard AVPictureInPictureController.isPictureInPictureSupported(), let host = webview else { return }
      current = CallWindow(host: host)
      window = current
    }
    CallHub.window = current
    current.show(name: args.partnerName, partnerCamera: args.partnerCamera, ownCamera: args.ownCamera, position: position)
  }

  @objc private func returning() {
    guard #available(iOS 15.0, *) else { return }
    (window as? CallWindow)?.stopFloating()
  }
}

final class OwnTile: UIView {
  override class var layerClass: AnyClass {
    return AVCaptureVideoPreviewLayer.self
  }

  var preview: AVCaptureVideoPreviewLayer {
    return layer as! AVCaptureVideoPreviewLayer
  }
}

final class CallStage: UIView {
  let partner = UIImageView()
  let name = UILabel()
  let own = OwnTile()

  override init(frame: CGRect) {
    super.init(frame: frame)
    backgroundColor = UIColor(red: 0.043, green: 0.055, blue: 0.141, alpha: 1)
    partner.contentMode = .scaleAspectFill
    partner.clipsToBounds = true
    name.textAlignment = .center
    name.textColor = UIColor(red: 0.945, green: 0.949, blue: 1, alpha: 1)
    name.font = UIFont.systemFont(ofSize: 34, weight: .bold)
    name.adjustsFontSizeToFitWidth = true
    name.minimumScaleFactor = 0.3
    own.clipsToBounds = true
    own.preview.videoGravity = .resizeAspectFill
    own.isHidden = true
    addSubview(partner)
    addSubview(name)
    addSubview(own)
  }

  required init?(coder: NSCoder) {
    return nil
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    partner.frame = bounds
    name.frame = bounds.insetBy(dx: bounds.width * 0.08, dy: 0)
    let width = bounds.width * 0.3
    let height = width * 4 / 3
    let margin = bounds.width * 0.05
    own.frame = CGRect(x: bounds.width - width - margin, y: bounds.height - height - margin, width: width, height: height)
    own.layer.cornerRadius = width * 0.14
  }
}

@available(iOS 15.0, *)
final class CallWindow: NSObject, AVPictureInPictureControllerDelegate, PartnerFrames {
  private let source = UIView()
  private let content = AVPictureInPictureVideoCallViewController()
  private let stage = CallStage()
  private var controller: AVPictureInPictureController?
  private var camera: OwnCamera?
  private var wantsOwn = false
  private var position: AVCaptureDevice.Position = .front
  private var partnerOn = false
  private var floating = false
  private let decode = DispatchQueue(label: "chat.commy.call-pip.decode")
  private let lock = NSLock()
  private var latest: Data?
  private var showing = false
  private var decoding = false

  init(host: WKWebView) {
    super.init()
    source.frame = host.bounds
    source.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    source.isUserInteractionEnabled = false
    source.backgroundColor = .clear
    host.addSubview(source)
    content.preferredContentSize = CGSize(width: 1080, height: 1920)
    stage.frame = content.view.bounds
    stage.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    content.view.addSubview(stage)
    let spec = AVPictureInPictureController.ContentSource(activeVideoCallSourceView: source, contentViewController: content)
    let controller = AVPictureInPictureController(contentSource: spec)
    controller.canStartPictureInPictureAutomaticallyFromInline = true
    controller.delegate = self
    self.controller = controller
  }

  func show(name: String, partnerCamera: Bool, ownCamera: Bool, position: AVCaptureDevice.Position) {
    stage.name.text = name
    partnerOn = partnerCamera
    stage.partner.isHidden = !partnerCamera
    stage.name.isHidden = partnerCamera
    if !partnerCamera {
      stage.partner.image = nil
    }
    wantsOwn = ownCamera
    if self.position != position {
      self.position = position
      stopOwn()
    }
    refreshOwn()
  }

  func stopFloating() {
    if controller?.isPictureInPictureActive == true {
      controller?.stopPictureInPicture()
    }
  }

  func close() {
    stopFloating()
    setFloating(false)
    stopOwn()
    controller?.delegate = nil
    controller = nil
    source.removeFromSuperview()
  }

  func partnerFrame(_ data: Data) {
    lock.lock()
    latest = data
    let go = showing && !decoding
    if go {
      decoding = true
    }
    lock.unlock()
    if go {
      paint(data)
    }
  }

  private func paint(_ data: Data) {
    decode.async { [weak self] in
      let image = UIImage(data: data)?.preparingForDisplay()
      DispatchQueue.main.async {
        guard let self = self else { return }
        self.lock.lock()
        self.decoding = false
        self.lock.unlock()
        if let image = image, self.partnerOn {
          self.stage.partner.image = image
        }
      }
    }
  }

  private func setFloating(_ on: Bool) {
    floating = on
    lock.lock()
    showing = on
    let pending = on && !decoding ? latest : nil
    if pending != nil {
      decoding = true
    }
    lock.unlock()
    if let pending = pending {
      paint(pending)
    }
  }

  private func refreshOwn() {
    if floating && wantsOwn && OwnCamera.allowedInBackground {
      if camera == nil, let started = OwnCamera(position: position) {
        camera = started
        stage.own.preview.session = started.session
        started.start()
      }
    } else {
      stopOwn()
    }
    stage.own.isHidden = camera == nil
  }

  private func stopOwn() {
    camera?.stop()
    camera = nil
    stage.own.preview.session = nil
    stage.own.isHidden = true
  }

  func pictureInPictureControllerWillStartPictureInPicture(_ pictureInPictureController: AVPictureInPictureController) {
    setFloating(true)
    refreshOwn()
  }

  func pictureInPictureControllerDidStopPictureInPicture(_ pictureInPictureController: AVPictureInPictureController) {
    setFloating(false)
    refreshOwn()
  }

  func pictureInPictureController(_ pictureInPictureController: AVPictureInPictureController, failedToStartPictureInPictureWithError error: Error) {
    setFloating(false)
    refreshOwn()
  }

  func pictureInPictureController(_ pictureInPictureController: AVPictureInPictureController, restoreUserInterfaceForPictureInPictureStopWithCompletionHandler completionHandler: @escaping (Bool) -> Void) {
    completionHandler(true)
  }
}

final class OwnCamera: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
  static let fps = 15.0
  let session = AVCaptureSession()
  private let queue = DispatchQueue(label: "chat.commy.call-pip.camera")
  private let context = CIContext()
  private var lastSent: CFTimeInterval = 0

  static var allowedInBackground: Bool {
    if #available(iOS 16.0, *) {
      return AVCaptureSession().isMultitaskingCameraAccessSupported
    }
    return false
  }

  init?(position: AVCaptureDevice.Position) {
    super.init()
    session.beginConfiguration()
    if session.canSetSessionPreset(.vga640x480) {
      session.sessionPreset = .vga640x480
    }
    guard let device = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: position) ?? AVCaptureDevice.default(for: .video),
          let input = try? AVCaptureDeviceInput(device: device),
          session.canAddInput(input) else {
      session.commitConfiguration()
      return nil
    }
    session.addInput(input)
    let output = AVCaptureVideoDataOutput()
    output.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA]
    output.alwaysDiscardsLateVideoFrames = true
    output.setSampleBufferDelegate(self, queue: queue)
    guard session.canAddOutput(output) else {
      session.commitConfiguration()
      return nil
    }
    session.addOutput(output)
    if let connection = output.connection(with: .video) {
      if #available(iOS 17.0, *) {
        if connection.isVideoRotationAngleSupported(90) {
          connection.videoRotationAngle = 90
        }
      } else if connection.isVideoOrientationSupported {
        connection.videoOrientation = .portrait
      }
    }
    if #available(iOS 16.0, *), session.isMultitaskingCameraAccessSupported {
      session.isMultitaskingCameraAccessEnabled = true
    }
    session.commitConfiguration()
  }

  func start() {
    queue.async {
      self.session.startRunning()
    }
  }

  func stop() {
    queue.async {
      self.session.stopRunning()
    }
  }

  func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
    let now = CACurrentMediaTime()
    guard now - lastSent >= 1.0 / OwnCamera.fps, let sink = CallHub.sink, let pixels = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
    lastSent = now
    let image = CIImage(cvPixelBuffer: pixels)
    let quality = CIImageRepresentationOption(rawValue: kCGImageDestinationLossyCompressionQuality as String)
    guard let space = CGColorSpace(name: CGColorSpace.sRGB),
          let jpeg = context.jpegRepresentation(of: image, colorSpace: space, options: [quality: 0.6]) else { return }
    let width = UInt32(image.extent.width)
    let height = UInt32(image.extent.height)
    jpeg.withUnsafeBytes { raw in
      guard let base = raw.bindMemory(to: UInt8.self).baseAddress else { return }
      sink(base, raw.count, width, height)
    }
  }
}

@_cdecl("init_plugin_commy_call_pip")
func initPlugin() -> Plugin {
  return CallPipPlugin()
}

import Foundation

/// Draws the Mermaid diagrams near the screen, one at a time and away from the main thread.
final class NoteDiagrams {
	var onDrawn: (_ source: String, _ picture: SvgPicture?) -> Void = { _, _ in }

	private var wanted: [String] = []
	private var isDrawing = false
	/// What was asked for another note or look has another number.
	private var generation = 0
	private let work = DispatchQueue(label: "app.pitaya.note-diagrams", qos: .utility)

	func clear() {
		generation += 1
		wanted = []
		isDrawing = false
	}

	/// What is no longer near the screen when its turn comes is not drawn.
	func want(_ sources: [String], _ look: NoteLook) {
		wanted = sources
		drawNext(look)
	}

	private func drawNext(_ look: NoteLook) {
		guard !isDrawing, let source = wanted.first else { return }
		isDrawing = true
		let asked = generation
		work.async {
			let picture = look.drawDiagram(source: source)
			DispatchQueue.main.async { [weak self] in
				guard let self, asked == generation else { return }
				isDrawing = false
				wanted.removeAll { $0 == source }
				onDrawn(source, picture)
				drawNext(look)
			}
		}
	}
}

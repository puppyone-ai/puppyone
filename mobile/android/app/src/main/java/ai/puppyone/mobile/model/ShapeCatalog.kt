package ai.puppyone.mobile.model

import uniffi.po_mobile.AppearanceInUse
import uniffi.po_mobile.AppearanceSuggestions
import uniffi.po_mobile.computerMarks
import uniffi.po_mobile.suggestAppearance

/** Pure rendering data. Real accounts do not load example chats, files,
 * account details or billing status to draw a computer. */
internal class ShapeCatalog private constructor(
    val shapes: Map<String, ShapeInfo>,
    val order: List<String>,
    val pickerOrder: List<String>,
    val colors: List<String>,
    private val suggest: (List<Computer>) -> AppearanceSuggestions,
) {
    fun suggestions(computers: List<Computer>) = suggest(computers.filter { it.isCloud })

    companion object {
        fun live(): ShapeCatalog {
            val marks = computerMarks()
            return ShapeCatalog(
                marks.shapes.associate { mark ->
                    mark.id to ShapeInfo(mark.nickname, mark.screen?.map(Float::toDouble), mark.led?.map(Float::toDouble))
                },
                marks.shapes.map { it.id }, marks.pickerOrder, marks.colors,
            ) { cloud ->
                suggestAppearance(cloud.map { AppearanceInUse(it.shape, it.color, it.name) })
            }
        }

        /** Local JVM previews have no native library. */
        fun preview(data: SampleData) = ShapeCatalog(data.shapes, data.shapeOrder, data.pickerOrder, data.quietColors) {
            AppearanceSuggestions(data.pickerOrder, data.quietColors.first(), data.shapes.mapValues { it.value.nick })
        }
    }
}

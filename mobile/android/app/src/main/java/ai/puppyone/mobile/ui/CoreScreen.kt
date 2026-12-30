package ai.puppyone.mobile.ui

// The shared client negotiates a video or raw stream. Android renders the resulting frames.

import ai.puppyone.mobile.screen.ScreenFeed
import ai.puppyone.mobile.model.Store
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.po_mobile.ScreenState

/** The live picture; once you've taken over, drag moves the pointer and a tap clicks. */
@Composable
fun LiveScreenView(store: Store, cid: String, modifier: Modifier = Modifier, interactive: Boolean = false, compact: Boolean = false) {
    val feed = store.screen(cid)
    // The compact pill is a passive observer, never a request to wake compute.
    if (!compact) DisposableEffect(feed) {
        feed.attach()
        onDispose { feed.detach() }
    }
    val live = feed.state is ScreenState.Live
    LaunchedEffect(feed, feed.canControl, live) {
        if (!feed.canControl || !live) store.tookOver.remove(cid)
    }
    val ratio = if (feed.width > 0 && feed.height > 0) feed.width.toFloat() / feed.height else 4f / 3f
    var view by remember { mutableStateOf(IntSize.Zero) }
    fun remote(p: Offset) = if (view.width == 0 || view.height == 0) Offset.Zero else
        Offset(p.x.coerceIn(0f, view.width.toFloat()) / view.width * feed.width, p.y.coerceIn(0f, view.height.toFloat()) / view.height * feed.height)
    Box(
        modifier.aspectRatio(ratio).background(Color.Black)
            .then(if (interactive && live && feed.canControl) Modifier
                .pointerInput(feed) { view = size; detectTapGestures { feed.click(remote(it)) } }
                .pointerInput(feed) { view = size; detectDragGestures { ch, _ -> feed.move(remote(ch.position)) } }
            else Modifier),
        contentAlignment = Alignment.Center,
    ) {
        feed.image?.let { Image(it, null, Modifier.fillMaxSize().alpha(if (live) 1f else 0.35f), contentScale = ContentScale.FillBounds) }
        if (!compact && !live) StateLine(feed)
    }
}

/** Why there's no live picture yet, and the way on. */
@Composable
private fun StateLine(feed: ScreenFeed) {
    Column(Modifier.padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        val text: String
        var action: Pair<String, () -> Unit>? = null
        when (val s = feed.state) {
            is ScreenState.Opening -> { CircularProgressIndicator(Modifier.size(28.dp), color = Color.White); text = s.stage.ifEmpty { "Connecting…" } }
            ScreenState.Asleep -> { text = "Asleep"; action = "Wake" to { feed.retry(true) } }
            ScreenState.PlanRequired -> text = "Your plan doesn’t include a screen."
            is ScreenState.NoDesktop -> text = if (s.pending) "Adding a desktop to this computer…" else "This computer has no desktop."
            ScreenState.Off -> text = "Its screen is turned off."
            ScreenState.Unavailable -> text = "No screen here."
            is ScreenState.Failed -> { text = s.message; action = "Try again" to { feed.retry(false) } }
            is ScreenState.Live -> text = ""
        }
        Text(text, color = Color.White.copy(alpha = 0.85f), fontSize = 13.sp, textAlign = TextAlign.Center)
        action?.let { (label, run) ->
            FilledTonalButton(run, colors = ButtonDefaults.filledTonalButtonColors(containerColor = Color.White.copy(alpha = 0.15f), contentColor = Color.White)) { Text(label) }
        }
    }
}

/** Typing on the computer while you're in control. */
@Composable
fun ScreenKeyboard(feed: ScreenFeed, name: String, modifier: Modifier = Modifier) {
    var text by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        listOf("escape" to "Esc", "tab" to "Tab", "backspace" to "⌫").forEach { (key, label) ->
            FilledTonalButton({ feed.press(key) }, Modifier.height(40.dp),
                colors = ButtonDefaults.filledTonalButtonColors(containerColor = Color.White.copy(alpha = 0.15f), contentColor = Color.White)) { Text(label) }
        }
        TextField(
            text, { text = it }, Modifier.weight(1f).focusRequester(focus),
            placeholder = { Text("Type on $name") }, singleLine = true, shape = RoundedCornerShape(20.dp),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send, autoCorrectEnabled = false),
            keyboardActions = KeyboardActions(onSend = { feed.type(text); feed.press("enter"); text = "" }),
            colors = TextFieldDefaults.colors(
                focusedContainerColor = Color.White.copy(alpha = 0.14f), unfocusedContainerColor = Color.White.copy(alpha = 0.14f),
                focusedTextColor = Color.White, unfocusedTextColor = Color.White,
                focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
            ),
        )
    }
}

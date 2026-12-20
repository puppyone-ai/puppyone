package ai.puppyone.mobile.ui

import ai.puppyone.mobile.R
import ai.puppyone.mobile.model.Appearance
import ai.puppyone.mobile.model.Route
import ai.puppyone.mobile.model.Store
import ai.puppyone.mobile.model.creationDestination
import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LargeTopAppBar
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import kotlinx.coroutines.launch
import kotlinx.coroutines.CancellationException
import uniffi.po_mobile.AccessDevice

/** A rounded group of rows on the grouped background. */
@Composable
fun Group(content: @Composable () -> Unit) {
    Surface(shape = RoundedCornerShape(16.dp), color = MaterialTheme.colorScheme.surfaceContainerLowest,
        modifier = Modifier.padding(horizontal = 16.dp).fillMaxWidth()) { Column { content() } }
}

@Composable
fun GroupTitle(t: String) =
    Text(t, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(start = 32.dp, top = 20.dp, bottom = 8.dp))

private val rowColors @Composable get() = ListItemDefaults.colors(containerColor = Color.Transparent)

/** Account, plan, notifications, appearance, computers, sign out. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(store: Store) {
    var signOut by remember { mutableStateOf(false) }
    Scaffold(
        containerColor = MaterialTheme.colorScheme.surfaceContainer,
        topBar = {
            LargeTopAppBar(title = { Text("Settings") },
                navigationIcon = { IconButton({ store.pop() }) { Sym(R.drawable.ms_arrow_back, tint = MaterialTheme.colorScheme.onSurface) } },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.surfaceContainer))
        },
    ) { pad ->
        Column(Modifier.padding(top = pad.calculateTopPadding()).fillMaxSize().verticalScroll(rememberScrollState()).navigationBarsPadding().padding(bottom = 24.dp)) {
            Group {
                ListItem(colors = rowColors, leadingContent = { Avatar(store.userName, 40.dp) },
                    headlineContent = { Text(store.userName) }, supportingContent = { Text(store.userEmail) })
            }
            if (store.hasPlan) {
                GroupTitle("Plan")
                Group {
                    Column(Modifier.padding(16.dp)) {
                        Row { Text(store.planName, Modifier.weight(1f)); Text("Resets ${store.planResets}", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                        LinearProgressIndicator({ store.planUsed.toFloat() }, Modifier.fillMaxWidth().padding(top = 14.dp, bottom = 10.dp))
                        Text("${(store.planUsed * 100).toInt()}% of this month’s credits used", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            if (store.spaces.isNotEmpty()) {
                GroupTitle("Organizations")
                Group {
                    store.spaces.forEach { sp ->
                        ListItem(colors = rowColors, headlineContent = { Text(sp.name) },
                            trailingContent = { Text("${store.computers.count { it.isCloud && it.organizationId == sp.id }}") })
                    }
                }
            }
            GroupTitle("Tell me when")
            Group {
                Toggle("An Agent finishes", store.notifyFinish) { store.notifyFinish = it; store.syncPush() }
                Toggle("An Agent needs me", store.notifyNeedsMe) { store.notifyNeedsMe = it; store.syncPush() }
                if (store.isSample) Toggle("A computer sleeps or wakes", store.notifySleepWake) { store.notifySleepWake = it }
            }
            Spacer(Modifier.height(16.dp))
            Group {
                Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 14.dp, bottom = 16.dp)) {
                    Text("Appearance", Modifier.padding(bottom = 12.dp))
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                        Appearance.entries.forEachIndexed { i, a ->
                            SegmentedButton(store.appearance == a, { store.appearance = a }, SegmentedButtonDefaults.itemShape(i, Appearance.entries.size)) { Text(a.label) }
                        }
                    }
                }
                ListItem(colors = rowColors, headlineContent = { Text("Computers") },
                    trailingContent = { Text("${store.computers.size}", style = MaterialTheme.typography.bodyMedium) },
                    modifier = Modifier.clickable { store.push(Route.Computers) })
            }
            if (store.core != null) AccessDevices(store)
            Spacer(Modifier.height(16.dp))
            Group {
                ListItem(colors = rowColors, leadingContent = { Sym(R.drawable.ms_logout, tint = MaterialTheme.colorScheme.error) },
                    headlineContent = { Text("Sign out", color = MaterialTheme.colorScheme.error) }, modifier = Modifier.clickable { signOut = true })
            }
        }
    }
    if (signOut) ConfirmDialog("Sign out?", "Agents on your computers keep working.", "Sign out", { signOut = false }) { store.signOut() }
}

@Composable
private fun AccessDevices(store: Store) {
    val core = store.core ?: return
    var visible by remember { mutableStateOf(false) }
    var devices by remember { mutableStateOf<List<AccessDevice>>(emptyList()) }
    var selected by remember { mutableStateOf<AccessDevice?>(null) }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    fun load(remove: AccessDevice? = null) {
        if (busy) return
        busy = true
        failed = false
        scope.launch {
            try {
                remove?.revoke()
                devices = core.accessDevices()
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (_: Exception) {
                devices = emptyList()
                failed = true
            } finally {
                busy = false
            }
        }
    }
    GroupTitle("Device Access")
    Group {
        ListItem(colors = rowColors, headlineContent = { Text("Devices with computer access") },
            trailingContent = { TextButton({ visible = true; load() }, enabled = !busy) {
                Text(if (visible) "Refresh" else "Show")
            } })
        if (visible) when {
            busy -> Text("Checking access…", Modifier.padding(16.dp))
            failed -> Text("Couldn’t verify device access. Check your sign-in and refresh.", Modifier.padding(16.dp))
            devices.isEmpty() -> Text("No devices have requested computer access yet.", Modifier.padding(16.dp))
            else -> devices.forEach { device ->
                ListItem(colors = rowColors, headlineContent = { Text(device.displayName()) },
                    supportingContent = { Text("${device.platform()} · ${device.registration().takeLast(6)}") },
                    trailingContent = {
                        if (device.isCurrent()) Text("This device")
                        else TextButton({ selected = device }) { Text("Revoke", color = MaterialTheme.colorScheme.error) }
                    })
            }
        }
    }
    selected?.let { device ->
        ConfirmDialog("Revoke computer access?", "${device.displayName()} (${device.registration().takeLast(6)}) will lose access. No computers or files are deleted.", "Revoke", { selected = null }) {
            selected = null
            load(device)
        }
    }
}

@Composable
private fun Toggle(t: String, on: Boolean, set: (Boolean) -> Unit) =
    ListItem(colors = rowColors, headlineContent = { Text(t) }, trailingContent = { Switch(on, set) }, modifier = Modifier.clickable { set(!on) })

/** All computers, and the two ways to add one. */
@Composable
fun ComputersScreen(store: Store) {
    Scaffold(topBar = { BackBar(store, { Text("Computers") }) }) { pad ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = pad.calculateTopPadding(), bottom = 32.dp)) {
            itemsIndexed(store.computers, key = { _, c -> c.id }) { _, c ->
                ListItem(
                    leadingContent = { ComputerMark(c, 32.dp, store.isBusy(c.id), store.shapes) },
                    headlineContent = { Text(c.name) },
                    supportingContent = { Text(if (c.isCloud) "Cloud · ${c.region ?: ""}" else c.hw ?: "Your computer") },
                    trailingContent = { Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) { StatusDot(c.status); Text(c.status.label) } },
                    modifier = Modifier.clickable { store.push(Route.ComputerR(c.id)) },
                )
            }
            item { GroupHeader("Add") }
            item {
                if (store.capabilities.provisioning) ListItem(leadingContent = { Sym(R.drawable.ms_cloud) }, headlineContent = { Text("New cloud computer") },
                    supportingContent = { Text("Keeps working when your phone is locked") }, modifier = Modifier.clickable { store.push(Route.NewComputer) })
                if (store.isSample) ListItem(leadingContent = { Sym(R.drawable.ms_laptop_mac) }, headlineContent = { Text("Your own computer") },
                    supportingContent = { Text("Open PuppyOne on your Mac or PC") }, modifier = Modifier.clickable { store.push(Route.UseOwnComputer) })
            }
        }
    }
}

private val SIZES = listOf("Small · 2 vCPU · 4 GB", "Medium · 4 vCPU · 8 GB", "Large · 8 vCPU · 16 GB")
private val REGIONS = listOf("Singapore", "Tokyo", "Frankfurt", "US West", "US East")

/** A new cloud computer: how it looks, what it's called, how big, where. */
@Composable
fun NewComputerScreen(store: Store) {
    val usedS = store.computers.map { it.shape }.toSet()
    val usedC = store.computers.map { it.color }.toSet()
    var shape by remember { mutableStateOf(store.shapeOrder.firstOrNull { it !in usedS } ?: store.shapeOrder.first()) }
    var color by remember { mutableStateOf(store.quietColors.firstOrNull { it !in usedC } ?: store.quietColors.first()) }
    var name by remember { mutableStateOf("") }
    var size by remember { mutableStateOf(SIZES[0]) }
    var region by remember { mutableStateOf(REGIONS[0]) }
    val scope = rememberCoroutineScope()
    val destinations = store.spaces.filter { it.canCreateProjects }
    var selectedOrg by rememberSaveable { mutableStateOf<String?>(null) }
    val destination = destinations.creationDestination(selectedOrg)
    var choosingOrg by remember { mutableStateOf(false) }
    val operation = rememberSaveable(name, shape, color, destination?.id) { java.util.UUID.randomUUID().toString() }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    Scaffold(topBar = {
        BackBar(store, { Text("New cloud computer") }) {
            Button({
                if (busy) return@Button
                busy = true
                error = null
                val label = name.ifBlank { store.shapes[shape]?.nick ?: "Cloud computer" }
                val intentShape = shape
                val intentColor = color
                selectedOrg = destination?.id
                scope.launch {
                    try {
                        val id = store.provision(label, intentShape, intentColor, size, region, operation, destination?.id)
                        if (store.signedIn && store.computer(id) != null) {
                            store.stack.removeAll { it == Route.NewComputer || it == Route.Computers }
                            store.push(Route.ComputerR(id))
                        }
                    } catch (e: kotlinx.coroutines.CancellationException) { throw e }
                    catch (e: Exception) { error = e.message ?: "Could not create computer. Try again." }
                    finally { busy = false }
                }
            }, Modifier.padding(end = 8.dp), enabled = !busy && store.capabilities.provisioning && (store.isSample || destination != null)) { Text(if (busy) "Creating…" else "Create") }
        }
    }) { pad ->
        Column(Modifier.padding(top = pad.calculateTopPadding()).fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp).navigationBarsPadding().imePadding()) {
            if (!store.isSample) {
                Box {
                    OutlinedButton(onClick = { choosingOrg = true }, enabled = !busy && destinations.isNotEmpty()) {
                        Text(destination?.name ?: "Select an organization")
                    }
                    DropdownMenu(expanded = choosingOrg, onDismissRequest = { choosingOrg = false }) {
                        destinations.forEach { org ->
                            DropdownMenuItem(text = { Text(org.name) }, onClick = {
                                selectedOrg = org.id
                                choosingOrg = false
                                error = null
                            })
                        }
                    }
                }
            }
            LookPicker(store, shape, color, { shape = it }, { color = it })
            OutlinedTextField(name, { name = it }, label = { Text("Name") }, placeholder = { Text(store.shapes[shape]?.nick ?: "") }, singleLine = true,
                modifier = Modifier.fillMaxWidth().padding(top = 24.dp))
            error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            if (store.capabilities.sizeAndRegion) {
                Pick("Size", size, SIZES) { size = it }
                Pick("Region", region, REGIONS) { region = it }
            }
            Text("Uses your plan’s credits while it’s awake; asleep it costs nothing.", style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(vertical = 16.dp))
        }
    }
}

@Composable
private fun Pick(label: String, value: String, options: List<String>, set: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box(Modifier.padding(top = 12.dp)) {
        ListItem(headlineContent = { Text(label) }, supportingContent = { Text(value) }, trailingContent = { Sym(R.drawable.ms_arrow_drop_down) },
            colors = rowColors, modifier = Modifier.clickable { open = true })
        DropdownMenu(open, { open = false }) { options.forEach { o -> DropdownMenuItem({ Text(o) }, { set(o); open = false }) } }
    }
}

/** Your own Mac or PC: install PuppyOne there and sign in with the same account. */
@Composable
fun UseOwnComputerScreen(store: Store) {
    val ctx = LocalContext.current
    Scaffold(topBar = { BackBar(store, { Text("Your own computer") }) }) { pad ->
        Column(Modifier.padding(top = pad.calculateTopPadding()).padding(horizontal = 8.dp)) {
            Step(1, "Open puppyone.ai on your Mac or PC", "Download PuppyOne and install it.")
            Step(2, "Sign in as ${store.userEmail}", "The same account as on this phone.")
            Step(3, "It shows up here", "Agents work in its folders while PuppyOne is open on it.")
            OutlinedButton({
                ctx.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "https://puppyone.ai/download"), null))
            }, Modifier.padding(16.dp).fillMaxWidth().height(48.dp)) { Text("Send the link to my computer") }
            Row(Modifier.padding(horizontal = 24.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Spinner(18.dp); Text("Waiting for your computer…", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

@Composable
private fun Step(n: Int, title: String, sub: String) {
    ListItem(
        leadingContent = {
            Box(Modifier.size(28.dp).background(MaterialTheme.colorScheme.primary, CircleShape), contentAlignment = Alignment.Center) {
                Text("$n", color = MaterialTheme.colorScheme.onPrimary, style = MaterialTheme.typography.labelLarge)
            }
        },
        headlineContent = { Text(title) }, supportingContent = { Text(sub) },
    )
}

/** A shell on the computer, in the chat's folder. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TerminalScreen(store: Store, cid: String, folder: String?) {
    val log = store.terminal[cid] ?: emptyList()
    var line by remember { mutableStateOf("") }
    val list = rememberLazyListState()
    val focus = remember { FocusRequester() }
    LaunchedEffect(log.size) { if (log.isNotEmpty()) list.animateScrollToItem(log.size) }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val bg = Color(0xFF111214)
    Column(Modifier.fillMaxSize().background(bg)) {
        TopAppBar(
            title = { Column { Text("Terminal", color = Color.White); Text("${store.computer(cid)?.name ?: ""} · ${folder ?: "~"}", style = MaterialTheme.typography.labelMedium, color = Color.Gray) } },
            navigationIcon = { IconButton({ store.pop() }) { Sym(R.drawable.ms_arrow_back, tint = Color.White) } },
            colors = TopAppBarDefaults.topAppBarColors(containerColor = bg),
        )
        LazyColumn(Modifier.weight(1f).fillMaxWidth().padding(horizontal = 14.dp), state = list) {
            item { Text("Connected to ${store.computer(cid)?.name ?: ""}. Type help.", color = Color.Gray, fontFamily = FontFamily.Monospace, fontSize = 13.sp) }
            itemsIndexed(log) { _, l ->
                Text(l, color = if (" $ " in l) Color(0xFF7BD88F) else Color.White, fontFamily = FontFamily.Monospace, fontSize = 13.sp, lineHeight = 19.sp)
            }
        }
        Row(Modifier.fillMaxWidth().background(Color(0xFF1B1C1F)).navigationBarsPadding().imePadding().padding(horizontal = 16.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically) {
            Text("$ ", color = Color(0xFF7BD88F), fontFamily = FontFamily.Monospace)
            BasicTextField(line, { line = it }, singleLine = true, cursorBrush = SolidColor(Color.White),
                textStyle = TextStyle(color = Color.White, fontFamily = FontFamily.Monospace, fontSize = 15.sp),
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Send),
                keyboardActions = KeyboardActions(onSend = { store.runTerminal(cid, folder, line); line = "" }),
                modifier = Modifier.weight(1f).focusRequester(focus))
        }
    }
}

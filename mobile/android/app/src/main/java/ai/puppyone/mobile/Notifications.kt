package ai.puppyone.mobile

import ai.puppyone.mobile.model.Agent
import ai.puppyone.mobile.model.Chat
import ai.puppyone.mobile.model.ChatState
import ai.puppyone.mobile.model.Decision
import ai.puppyone.mobile.model.Store
import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.drawable.Icon
import android.os.Build
import android.net.Uri

/**
 * While an Agent works: an Android 16 Live Update (a promoted ongoing notification; its chip sits in the status bar
 * with a running clock). When it needs you: a heads-up notification with Allow once / Deny right on it.
 * Only a locally verified request has actions. Remote push carries a generic hint only.
 */
object Notifications {
    private const val WORK = "work"
    private const val NEEDS = "needs"
    private const val DONE = "done"
    private val last = mutableMapOf<String, String>()

    private fun largeIcon(ctx: Context, agent: Agent): Icon = Icon.createWithResource(
        ctx, agent.artwork?.launcher ?: R.drawable.ms_terminal,
    ).apply {
        if (agent.artwork?.template != false) {
            setTint(if (ctx.resources.configuration.isNightModeActive) Color.WHITE else Color.BLACK)
        }
    }

    fun channels(ctx: Context) {
        val nm = ctx.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannels(listOf(
            NotificationChannel(WORK, "Agents working", NotificationManager.IMPORTANCE_DEFAULT).apply { setSound(null, null); enableVibration(false) },
            NotificationChannel(NEEDS, "Agents need you", NotificationManager.IMPORTANCE_HIGH),
            NotificationChannel(DONE, "Agents finish", NotificationManager.IMPORTANCE_DEFAULT),
        ))
    }

    fun allowed(ctx: Context) = ctx.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED &&
        ctx.getSystemService(NotificationManager::class.java).areNotificationsEnabled()

    private fun open(ctx: Context, chatId: String): PendingIntent =
        PendingIntent.getActivity(ctx, chatId.hashCode(), Intent(ctx, MainActivity::class.java).putExtra("chat", chatId).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

    private fun decision(ctx: Context, chatId: String, requestId: String, d: Decision): PendingIntent =
        PendingIntent.getBroadcast(ctx, (chatId + d.name).hashCode(),
            Intent(ctx, ApprovalReceiver::class.java)
                .setData(Uri.Builder().scheme("puppyone-approval").appendPath(chatId).appendPath(requestId).appendPath(d.name).build())
                .putExtra("chat", chatId).putExtra("request", requestId).putExtra("decision", d.name),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

    fun clear(ctx: Context) {
        last.clear()
        ctx.getSystemService(NotificationManager::class.java).cancelAll()
    }

    fun sync(ctx: Context, store: Store) {
        if (!allowed(ctx)) return
        val nm = ctx.getSystemService(NotificationManager::class.java)
        for (ch in store.chats) {
            val id = ch.id.hashCode()
            val c = store.computer(ch.c) ?: continue
            val turn = ch.activityTurn
            when (ch.st) {
                ChatState.WORKING -> {
                    val step = if (ch.needsAnswer) "Waiting for an answer" else turn?.steps?.lastOrNull()?.let { "${it.v} ${it.o}" } ?: "Thinking"
                    val key = "w|$step"
                    if (last[ch.id] == key) continue
                    last[ch.id] = key
                    val b = Notification.Builder(ctx, WORK)
                        .setSmallIcon(R.drawable.ic_stat_puppy)
                        .setLargeIcon(largeIcon(ctx, ch.agent))
                        .setContentTitle(ch.t)
                        .setContentText("${ch.agent.label} · ${c.name} · $step")
                        .setOngoing(true)
                        .setOnlyAlertOnce(true)
                        .setUsesChronometer(true)
                        .setShowWhen(true)
                        .setWhen(turn?.startedAt ?: System.currentTimeMillis())
                        .setContentIntent(open(ctx, ch.id))
                        .setCategory(Notification.CATEGORY_PROGRESS)
                    if (Build.VERSION.SDK_INT >= 36) {
                        b.setStyle(Notification.ProgressStyle().setProgressIndeterminate(true))
                        b.setFlag(Notification.FLAG_PROMOTED_ONGOING, true)
                    }
                    nm.notify(id, b.build())
                }
                ChatState.APPROVAL -> {
                    val ask = turn?.ask
                    val actions = ch.approvalActions
                    val request = ch.approvalId
                    if (ask == null || request == null || actions == null || actions.resolving) {
                        if (last.remove(ch.id) != null) nm.cancel(id)
                        continue
                    }
                    val key = "a|$request|$actions|${ask.cmd}|${store.notifyNeedsMe}|${store.pushReady && !store.foreground}"
                    if (last[ch.id] == key) continue
                    last[ch.id] = key
                    nm.cancel(id)
                    // FCM posts the generic alert while the app is suspended.
                    // Only a locally reconciled foreground request gets actions.
                    if (!store.notifyNeedsMe || (store.pushReady && !store.foreground)) continue
                    nm.notify(id, Notification.Builder(ctx, NEEDS)
                        .setSmallIcon(R.drawable.ic_stat_puppy)
                        .setLargeIcon(largeIcon(ctx, ch.agent))
                        .setContentTitle("${ch.agent.label} wants to run")
                        .setContentText(ask.cmd)
                        .setSubText(c.name)
                        .setCategory(Notification.CATEGORY_CALL)
                        .setContentIntent(open(ctx, ch.id))
                        .setAutoCancel(true)
                        .apply {
                            if (actions.once) addAction(Notification.Action.Builder(null, "Allow once", decision(ctx, ch.id, request, Decision.ONCE)).build())
                            if (actions.deny) addAction(Notification.Action.Builder(null, "Deny", decision(ctx, ch.id, request, Decision.DENY)).build())
                        }
                        .build())
                }
                else -> if (last.remove(ch.id) != null) nm.cancel(id)
            }
        }
        val gone = last.keys.filter { store.chat(it) == null }
        gone.forEach { last.remove(it); nm.cancel(it.hashCode()) }
    }

    fun finished(ctx: Context, store: Store, ch: Chat) {
        if (!allowed(ctx) || !store.notifyFinish || store.foreground || store.pushReady) return
        last.remove(ch.id)
        ctx.getSystemService(NotificationManager::class.java).notify(ch.id.hashCode(), Notification.Builder(ctx, DONE)
            .setSmallIcon(R.drawable.ic_stat_puppy)
            .setLargeIcon(largeIcon(ctx, ch.agent))
            .setContentTitle("${ch.agent.label} finished")
            .setContentText(ch.t)
            .setContentIntent(open(ctx, ch.id))
            .setAutoCancel(true)
            .build())
    }
}

/** Allow once / Deny tapped on the notification. */
class ApprovalReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        val chat = intent.getStringExtra("chat") ?: return
        val request = intent.getStringExtra("request") ?: return
        val d = Decision.entries.firstOrNull { it.name == intent.getStringExtra("decision") } ?: return
        val store = Store.get(ctx)
        if (store.chat(chat)?.approvalId != request) return
        store.decide(chat, d, request)
    }
}

package ai.puppyone.mobile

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
import android.graphics.drawable.Icon
import android.os.Build

/**
 * While an Agent works: an Android 16 Live Update (a promoted ongoing notification; its chip sits in the status bar
 * with a running clock). When it needs you: a heads-up notification with Allow once / Deny right on it.
 * Posted locally while the app runs; a real backend would send them through FCM.
 */
object Notifications {
    private const val WORK = "work"
    private const val NEEDS = "needs"
    private const val DONE = "done"
    private val last = mutableMapOf<String, String>()

    fun channels(ctx: Context) {
        val nm = ctx.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannels(listOf(
            NotificationChannel(WORK, "Agents working", NotificationManager.IMPORTANCE_DEFAULT).apply { setSound(null, null); enableVibration(false) },
            NotificationChannel(NEEDS, "Agents need you", NotificationManager.IMPORTANCE_HIGH),
            NotificationChannel(DONE, "Agents finish", NotificationManager.IMPORTANCE_DEFAULT),
        ))
    }

    private fun allowed(ctx: Context) = ctx.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    private fun open(ctx: Context, chatId: String): PendingIntent =
        PendingIntent.getActivity(ctx, chatId.hashCode(), Intent(ctx, MainActivity::class.java).putExtra("chat", chatId).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

    private fun decision(ctx: Context, chatId: String, d: Decision): PendingIntent =
        PendingIntent.getBroadcast(ctx, (chatId + d.name).hashCode(),
            Intent(ctx, ApprovalReceiver::class.java).putExtra("chat", chatId).putExtra("decision", d.name),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

    fun sync(ctx: Context, store: Store) {
        if (!allowed(ctx)) return
        val nm = ctx.getSystemService(NotificationManager::class.java)
        for (ch in store.chats) {
            val id = ch.id.hashCode()
            val c = store.computer(ch.c) ?: continue
            val turn = ch.turns.lastOrNull()
            when (ch.st) {
                ChatState.WORKING -> {
                    val step = turn?.steps?.lastOrNull()?.let { "${it.v} ${it.o}" } ?: "Thinking"
                    val key = "w|$step"
                    if (last[ch.id] == key) continue
                    last[ch.id] = key
                    val b = Notification.Builder(ctx, WORK)
                        .setSmallIcon(R.drawable.ic_stat_puppy)
                        .setLargeIcon(Icon.createWithResource(ctx, ch.agent.icon))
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
                    val ask = turn?.ask ?: continue
                    val key = "a|${ask.cmd}"
                    if (last[ch.id] == key) continue
                    last[ch.id] = key
                    nm.cancel(id)
                    if (!store.notifyNeedsMe) continue
                    nm.notify(id, Notification.Builder(ctx, NEEDS)
                        .setSmallIcon(R.drawable.ic_stat_puppy)
                        .setLargeIcon(Icon.createWithResource(ctx, ch.agent.icon))
                        .setContentTitle("${ch.agent.label} wants to run")
                        .setContentText(ask.cmd)
                        .setSubText(c.name)
                        .setCategory(Notification.CATEGORY_CALL)
                        .setContentIntent(open(ctx, ch.id))
                        .setAutoCancel(true)
                        .addAction(Notification.Action.Builder(null, "Allow once", decision(ctx, ch.id, Decision.ONCE)).build())
                        .addAction(Notification.Action.Builder(null, "Deny", decision(ctx, ch.id, Decision.DENY)).build())
                        .build())
                }
                else -> if (last.remove(ch.id) != null) nm.cancel(id)
            }
        }
        val gone = last.keys.filter { store.chat(it) == null }
        gone.forEach { last.remove(it); nm.cancel(it.hashCode()) }
    }

    fun finished(ctx: Context, store: Store, ch: Chat) {
        if (!allowed(ctx) || !store.notifyFinish || store.foreground) return
        last.remove(ch.id)
        ctx.getSystemService(NotificationManager::class.java).notify(ch.id.hashCode(), Notification.Builder(ctx, DONE)
            .setSmallIcon(R.drawable.ic_stat_puppy)
            .setLargeIcon(Icon.createWithResource(ctx, ch.agent.icon))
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
        val d = Decision.valueOf(intent.getStringExtra("decision") ?: return)
        ctx.getSystemService(NotificationManager::class.java).cancel(chat.hashCode())
        Store.get(ctx).decide(chat, d)
    }
}

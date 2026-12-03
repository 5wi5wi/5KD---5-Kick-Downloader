package com.fivekd.downloader.core

import android.content.Context
import android.content.SharedPreferences

data class AppPreferences(
    val outputTreeUri: String = "",
    val outputFolderLabel: String = "",
    val resolution: Resolution = Resolution.R1080P60,
    val containerExt: ContainerExt = ContainerExt.MP4,
    val checkUpdatesOnLaunch: Boolean = true,
    val githubRepoOverride: String = "",
)

class ConfigStore(context: Context) {
    private val prefs: SharedPreferences =
        context.applicationContext.getSharedPreferences("fivekd_config", Context.MODE_PRIVATE)

    fun load(): AppPreferences = AppPreferences(
        outputTreeUri = prefs.getString(KEY_OUTPUT_URI, "").orEmpty().trim(),
        outputFolderLabel = prefs.getString(KEY_OUTPUT_LABEL, "").orEmpty().trim(),
        resolution = Resolution.fromShortLabel(prefs.getString(KEY_RESOLUTION, "1080p60")),
        containerExt = ContainerExt.fromExt(prefs.getString(KEY_CONTAINER, "mp4")),
        checkUpdatesOnLaunch = prefs.getBoolean(KEY_CHECK_UPDATES, true),
        githubRepoOverride = prefs.getString(KEY_GITHUB_REPO, "").orEmpty().trim(),
    )

    fun save(config: AppPreferences) {
        prefs.edit()
            .putString(KEY_OUTPUT_URI, config.outputTreeUri.trim())
            .putString(KEY_OUTPUT_LABEL, config.outputFolderLabel.trim())
            .putString(KEY_RESOLUTION, config.resolution.shortLabel)
            .putString(KEY_CONTAINER, config.containerExt.ext)
            .putBoolean(KEY_CHECK_UPDATES, config.checkUpdatesOnLaunch)
            .putString(KEY_GITHUB_REPO, config.githubRepoOverride.trim())
            .apply()
    }

    private companion object {
        const val KEY_OUTPUT_URI = "output_tree_uri"
        const val KEY_OUTPUT_LABEL = "output_folder_label"
        const val KEY_RESOLUTION = "resolution"
        const val KEY_CONTAINER = "container_ext"
        const val KEY_CHECK_UPDATES = "check_updates_on_launch"
        const val KEY_GITHUB_REPO = "github_repo_override"
    }
}

// SPDX-License-Identifier: GPL-3.0-only
package org.opengp150.suite

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.viewModels
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Build
import androidx.compose.material.icons.filled.FolderOpen
import androidx.compose.material.icons.filled.GraphicEq
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import org.opengp150.suite.ui.MidiMapperScreen
import org.opengp150.suite.ui.OpenGp150Theme
import org.opengp150.suite.ui.RigScreen
import org.opengp150.suite.ui.SettingsTunerScreen
import org.opengp150.suite.ui.StompDeckScreen
import org.opengp150.suite.ui.VaultScreen

class MainActivity : ComponentActivity() {
    private val vm: MainViewModel by viewModels()

    @OptIn(ExperimentalMaterial3Api::class)
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        vm.tryConnectUsb(this)
        setContent {
            OpenGp150Theme {
                var tab by rememberSaveable { mutableIntStateOf(0) }
                val tabs = listOf(
                    "Rig" to Icons.Default.GraphicEq,
                    "Stomps" to Icons.Default.Build,
                    "MIDI" to Icons.Default.Tune,
                    "Vault" to Icons.Default.FolderOpen,
                    "Setup" to Icons.Default.Settings,
                )
                Scaffold(
                    topBar = {
                        TopAppBar(
                            title = { Text("OpenGP150 Suite • ${vm.connectionKind.label}") },
                        )
                    },
                    bottomBar = {
                        NavigationBar {
                            tabs.forEachIndexed { idx, (label, icon) ->
                                NavigationBarItem(
                                    selected = tab == idx,
                                    onClick = { tab = idx },
                                    icon = { Icon(icon, contentDescription = label) },
                                    label = { Text(label) },
                                )
                            }
                        }
                    },
                ) { padding ->
                    Box(modifier = Modifier.fillMaxSize().padding(padding)) {
                        Column(Modifier.fillMaxSize()) {
                            when (tab) {
                                0 -> RigScreen(vm)
                                1 -> StompDeckScreen(vm)
                                2 -> MidiMapperScreen(vm)
                                3 -> VaultScreen(vm)
                                else -> SettingsTunerScreen(vm)
                            }
                        }
                    }
                }
            }
        }
    }
}

package dev.oxideck.app.ui

import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.NavigationRailItemDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.oxideck.app.R
import dev.oxideck.app.Shared
import dev.oxideck.app.app
import dev.oxideck.app.link.LinkState

enum class Place { Home, Screen, Files, Shelf, Oxishell, Session, Pane, Control }

/** What can be picked at the bottom, or at the side of a wide screen. */
private enum class Tab(val place: Place, val label: String, @DrawableRes val icon: Int) {
    Home(Place.Home, "Home", R.drawable.ic_home),
    Screen(Place.Screen, "Screen", R.drawable.ic_laptop),
    Oxishell(Place.Oxishell, "OxiShell", R.drawable.ic_terminal),
    Files(Place.Files, "Files", R.drawable.ic_folder),
    Shelf(Place.Shelf, "Shelf", R.drawable.ic_shelf),
}

/** From this width on, home stays visible next to the open page. */
private val WIDE = 840.dp

@Composable
fun Root(alertsOpened: Int, shared: Shared?, onSharedDone: () -> Unit) {
    val app = LocalContext.current.app
    val state by app.laptop.state.collectAsStateWithLifecycle()
    var place by rememberSaveable { mutableStateOf(Place.Home) }
    var session by rememberSaveable { mutableStateOf("") }
    var pane by rememberSaveable { mutableLongStateOf(0) }
    var paneTitle by rememberSaveable { mutableStateOf("") }
    // Where Back goes from a terminal.
    var paneFrom by rememberSaveable { mutableStateOf(Place.Oxishell) }
    val paired = state != LinkState.NotPaired && state != LinkState.Removed

    LaunchedEffect(alertsOpened) { if (alertsOpened > 0) place = Place.Home }
    LaunchedEffect(paired) { if (!paired) place = Place.Home }
    BackHandler(place != Place.Home) { place = if (place == Place.Pane) paneFrom else Place.Home }

    fun openPane(id: Long, title: String, from: Place) {
        pane = id
        paneTitle = title
        paneFrom = from
        place = Place.Pane
    }

    Surface(Modifier.fillMaxSize()) {
        when {
            !paired -> PairScreen(removed = state == LinkState.Removed)
            place == Place.Screen -> LaptopScreen(onBack = { place = Place.Home })
            else -> BoxWithConstraints {
                val wide = maxWidth >= WIDE
                val back = if (wide) null else ({ place = Place.Home })
                val home = @Composable {
                    HomeScreen(
                        state,
                        onOpenSession = {
                            session = it
                            place = Place.Session
                        },
                        onOpenPane = { id, title -> openPane(id, title, Place.Home) },
                        onControl = { place = Place.Control },
                    )
                }
                // Moves to the side when one of its terminals is open, without connecting again.
                val oxishell = remember {
                    movableContentOf { open: Long? -> OxishellScreen(open) { id, title -> openPane(id, title, Place.Oxishell) } }
                }
                val paneNextToList = wide && place == Place.Pane && paneFrom == Place.Oxishell
                val page = @Composable {
                    when (place) {
                        Place.Files -> FilesScreen()
                        Place.Shelf -> ShelfScreen()
                        Place.Control -> ControlScreen { place = Place.Home }
                        Place.Session -> SessionScreen(session, back)
                        Place.Pane -> PaneScreen(pane, paneTitle, if (wide) null else ({ place = paneFrom }))
                        else -> oxishell(null)
                    }
                }
                if (wide) {
                    Row {
                        SideBar(place) { place = it }
                        Box(Modifier.width(380.dp).fillMaxHeight()) { if (paneNextToList) oxishell(pane) else home() }
                        VerticalDivider()
                        Box(Modifier.weight(1f)) { page() }
                    }
                } else if (Tab.entries.any { it.place == place }) {
                    Column {
                        val below = WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom)
                        Box(Modifier.weight(1f).consumeWindowInsets(below)) {
                            if (place == Place.Home) home() else page()
                        }
                        BottomBar(place) { place = it }
                    }
                } else {
                    page()
                }
            }
        }
        if (paired && shared != null) SendDialog(shared, onSharedDone)
    }
}

@Composable
private fun BottomBar(place: Place, onOpen: (Place) -> Unit) {
    NavigationBar(containerColor = MaterialTheme.colorScheme.surfaceContainerLow) {
        Tab.entries.forEach { tab ->
            NavigationBarItem(
                selected = tab.place == place,
                onClick = { onOpen(tab.place) },
                icon = { AppIcon(tab.icon, null) },
                label = { Text(tab.label) },
                colors = NavigationBarItemDefaults.colors(
                    selectedIconColor = MaterialTheme.colorScheme.onPrimaryContainer,
                    selectedTextColor = MaterialTheme.colorScheme.onPrimaryContainer,
                    indicatorColor = MaterialTheme.colorScheme.primaryContainer,
                ),
            )
        }
    }
}

/** Home is visible next to OxiShell, so it has no entry for that. */
@Composable
private fun SideBar(place: Place, onOpen: (Place) -> Unit) {
    val current = if (place == Place.Home || place == Place.Pane) Place.Oxishell else place
    NavigationRail(containerColor = MaterialTheme.colorScheme.surfaceContainerLow) {
        Spacer(Modifier.height(12.dp))
        Tab.entries.filter { it != Tab.Home }.forEach { tab ->
            NavigationRailItem(
                selected = tab.place == current,
                onClick = { onOpen(tab.place) },
                icon = { AppIcon(tab.icon, null) },
                label = { Text(tab.label) },
                modifier = Modifier.padding(vertical = 6.dp),
                colors = NavigationRailItemDefaults.colors(
                    selectedIconColor = MaterialTheme.colorScheme.onPrimaryContainer,
                    selectedTextColor = MaterialTheme.colorScheme.onPrimaryContainer,
                    indicatorColor = MaterialTheme.colorScheme.primaryContainer,
                ),
            )
        }
    }
}

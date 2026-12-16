package com.rapc.app

import android.os.Bundle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.fragment.app.FragmentActivity
import com.rapc.app.ui.RapcApp
import com.rapc.app.ui.RapcViewModel
import com.rapc.app.ui.theme.RapcTheme

class MainActivity : FragmentActivity() {
    private val viewModel: RapcViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            RapcTheme {
                RapcApp(activity = this, viewModel = viewModel)
            }
        }
    }
}

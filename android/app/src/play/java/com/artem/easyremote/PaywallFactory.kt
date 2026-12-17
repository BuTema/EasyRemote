package com.artem.easyremote

import android.app.Activity
import android.content.Context
import com.android.billingclient.api.BillingClient
import com.android.billingclient.api.BillingClientStateListener
import com.android.billingclient.api.AcknowledgePurchaseParams
import com.android.billingclient.api.BillingFlowParams
import com.android.billingclient.api.BillingResult
import com.android.billingclient.api.ConsumeParams
import com.android.billingclient.api.PendingPurchasesParams
import com.android.billingclient.api.ProductDetails
import com.android.billingclient.api.Purchase
import com.android.billingclient.api.PurchasesUpdatedListener
import com.android.billingclient.api.QueryProductDetailsParams
import com.android.billingclient.api.QueryPurchasesParams
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * Google Play build: one consumable in-app product, [PRODUCT_ID] (price set in Play Console, 100 UAH),
 * plus the subscription [REMOTE_ID] ("remote access", $1 per month) that unlocks addresses outside the
 * local network. The two are independent.
 *
 * A purchase that has not been consumed yet *is* the credit, so nothing is stored locally and the
 * credits survive reinstalling the app: Play remembers unconsumed purchases. The purchase is
 * consumed only after the extra PC has been paired. (Play refunds purchases that are neither
 * consumed nor acknowledged after 3 days.)
 */
private class PlayPaywall(context: Context) : Paywall, PurchasesUpdatedListener {
    private val _state = MutableStateFlow(PaywallState(enabled = true, remoteAllowed = false))
    override val state: StateFlow<PaywallState> = _state

    private val prefs = context.applicationContext.getSharedPreferences("billing", Context.MODE_PRIVATE)
    private var details: ProductDetails? = null
    private var remoteDetails: ProductDetails? = null
    private var owned: List<Purchase> = emptyList()

    private val client: BillingClient = BillingClient.newBuilder(context.applicationContext)
        .setListener(this)
        .enablePendingPurchases(PendingPurchasesParams.newBuilder().enableOneTimeProducts().build())
        .build()

    private fun update(block: (PaywallState) -> PaywallState) {
        _state.value = block(_state.value)
    }

    private fun whenReady(onFail: (String) -> Unit = {}, block: () -> Unit) {
        if (client.isReady) {
            block()
            return
        }
        client.startConnection(object : BillingClientStateListener {
            override fun onBillingSetupFinished(result: BillingResult) {
                if (result.responseCode == BillingClient.BillingResponseCode.OK) {
                    block()
                } else {
                    onFail("Google Play Billing is not available (${result.responseCode}).")
                }
            }

            override fun onBillingServiceDisconnected() {}
        })
    }

    init {
        // The subscription was seen active recently: keep remote access working while Play cannot be asked
        // (offline, Play Store busy). The grace period is short, a cancelled subscription is noticed.
        val until = prefs.getLong("remote_until_wall", 0L)
        if (System.currentTimeMillis() < until) _state.value = _state.value.copy(remoteAllowed = true)
    }

    override fun refresh() {
        whenReady(onFail = { m -> update { it.copy(message = m) } }) {
            loadDetails()
            loadOwned()
            loadRemote()
        }
    }

    private fun loadRemote() {
        val product = QueryProductDetailsParams.Product.newBuilder()
            .setProductId(REMOTE_ID)
            .setProductType(BillingClient.ProductType.SUBS)
            .build()
        client.queryProductDetailsAsync(QueryProductDetailsParams.newBuilder().setProductList(listOf(product)).build()) { result, queried ->
            if (result.responseCode == BillingClient.BillingResponseCode.OK) {
                remoteDetails = queried.productDetailsList.firstOrNull()
                val phases = remoteDetails?.subscriptionOfferDetails?.firstOrNull()?.pricingPhases?.pricingPhaseList
                // the last phase is the regular price (earlier ones can be a free trial or intro price)
                update { it.copy(remotePrice = phases?.lastOrNull()?.formattedPrice) }
            }
        }
        val params = QueryPurchasesParams.newBuilder().setProductType(BillingClient.ProductType.SUBS).build()
        client.queryPurchasesAsync(params) { result, purchases ->
            if (result.responseCode != BillingClient.BillingResponseCode.OK) return@queryPurchasesAsync
            val active = purchases.filter { REMOTE_ID in it.products && it.purchaseState == Purchase.PurchaseState.PURCHASED }
            active.filter { !it.isAcknowledged }.forEach { p ->
                // an unacknowledged purchase is refunded by Google after 3 days
                client.acknowledgePurchase(AcknowledgePurchaseParams.newBuilder().setPurchaseToken(p.purchaseToken).build()) {}
            }
            val on = active.isNotEmpty()
            prefs.edit().putLong("remote_until_wall", if (on) System.currentTimeMillis() + GRACE_MS else 0L).apply()
            update { it.copy(remoteAllowed = on, busy = false) }
        }
    }

    override fun subscribeRemote(activity: Activity) {
        val d = remoteDetails
        val offer = d?.subscriptionOfferDetails?.firstOrNull()
        if (d == null || offer == null) {
            refresh()
            update { it.copy(message = "Loading the subscription from Google Play… try again in a moment.") }
            return
        }
        update { it.copy(busy = true, message = null) }
        val productParams = BillingFlowParams.ProductDetailsParams.newBuilder()
            .setProductDetails(d)
            .setOfferToken(offer.offerToken)
            .build()
        val flow = BillingFlowParams.newBuilder().setProductDetailsParamsList(listOf(productParams)).build()
        val result = client.launchBillingFlow(activity, flow)
        if (result.responseCode != BillingClient.BillingResponseCode.OK) {
            update { it.copy(busy = false, message = "Could not start the subscription (${result.responseCode}).") }
        }
    }

    private fun loadDetails() {
        val product = QueryProductDetailsParams.Product.newBuilder()
            .setProductId(PRODUCT_ID)
            .setProductType(BillingClient.ProductType.INAPP)
            .build()
        val params = QueryProductDetailsParams.newBuilder().setProductList(listOf(product)).build()
        client.queryProductDetailsAsync(params) { result, queried ->
            if (result.responseCode == BillingClient.BillingResponseCode.OK) {
                details = queried.productDetailsList.firstOrNull()
                val price = details?.oneTimePurchaseOfferDetails?.formattedPrice
                update { it.copy(price = price, message = if (details == null) "The product is not set up in Google Play yet." else it.message) }
            }
        }
    }

    private fun loadOwned() {
        val params = QueryPurchasesParams.newBuilder().setProductType(BillingClient.ProductType.INAPP).build()
        client.queryPurchasesAsync(params) { result, purchases ->
            if (result.responseCode == BillingClient.BillingResponseCode.OK) {
                val mine = purchases.filter { PRODUCT_ID in it.products }
                owned = mine.filter { it.purchaseState == Purchase.PurchaseState.PURCHASED }
                val pending = mine.any { it.purchaseState == Purchase.PurchaseState.PENDING }
                update {
                    it.copy(
                        credits = owned.size,
                        busy = false,
                        message = if (pending && owned.isEmpty()) "Your payment is pending. It will unlock when Google confirms it." else null,
                    )
                }
            }
        }
    }

    override fun buy(activity: Activity) {
        val d = details
        if (d == null) {
            refresh()
            update { it.copy(message = "Loading the price from Google Play… try again in a moment.") }
            return
        }
        update { it.copy(busy = true, message = null) }
        val productParams = BillingFlowParams.ProductDetailsParams.newBuilder().setProductDetails(d).build()
        val flow = BillingFlowParams.newBuilder().setProductDetailsParamsList(listOf(productParams)).build()
        val result = client.launchBillingFlow(activity, flow)
        if (result.responseCode != BillingClient.BillingResponseCode.OK) {
            update { it.copy(busy = false, message = "Could not start the purchase (${result.responseCode}).") }
        }
    }

    override fun onPurchasesUpdated(result: BillingResult, purchases: MutableList<Purchase>?) {
        when (result.responseCode) {
            BillingClient.BillingResponseCode.OK -> { loadOwned(); loadRemote() }
            BillingClient.BillingResponseCode.USER_CANCELED -> update { it.copy(busy = false) }
            BillingClient.BillingResponseCode.ITEM_ALREADY_OWNED -> { loadOwned(); loadRemote() }
            else -> update { it.copy(busy = false, message = "Purchase failed (${result.responseCode}).") }
        }
    }

    override fun consumeOne() {
        val purchase = owned.firstOrNull() ?: return
        whenReady {
            val params = ConsumeParams.newBuilder().setPurchaseToken(purchase.purchaseToken).build()
            client.consumeAsync(params) { _, _ -> loadOwned() }
        }
    }

    private companion object {
        const val PRODUCT_ID = "extra_pc"
        const val REMOTE_ID = "remote_access"
        const val GRACE_MS = 3L * 24 * 60 * 60 * 1000
    }
}

fun createPaywall(context: Context): Paywall = PlayPaywall(context)

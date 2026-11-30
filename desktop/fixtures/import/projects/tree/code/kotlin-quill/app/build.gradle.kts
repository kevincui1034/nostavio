plugins { id("com.android.application") }
dependencies {
    implementation(libs.ktor.client.core)
    implementation("io.coil-kt:coil-compose:2.7.0") // images
    testImplementation("junit:junit:4.13.2")
}

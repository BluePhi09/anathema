/*
 * A device named EC for macOS. AppleUSBHostResourcesTypeCBPC::probe and AppleBusPowerController::start wait
 * without a timeout for an IOACPIPlatformDevice named "EC" as soon as the machine has any PNP0C09 device, and
 * PC firmware calls its embedded controller EC0, H_EC, ECDV and so on. This one has no resources and no
 * methods, so nothing drives it; it only ends the wait. It is under \_SB so the table fits every machine,
 * and is absent for every OS but Darwin. The firmware's own controller is left alone.
 *
 * iasl -p SSDT-EC SSDT-EC.dsl, then \anathema\acpi\SSDT-EC.aml on the boot volume.
 */
DefinitionBlock ("", "SSDT", 2, "ANTHMA", "EC", 0x00000001)
{
    Scope (\_SB)
    {
        Device (EC)
        {
            Name (_HID, "ACID0001")
            Method (_STA, 0, NotSerialized)
            {
                If (_OSI ("Darwin"))
                {
                    Return (0x0F)
                }
                Return (Zero)
            }
        }
    }
}

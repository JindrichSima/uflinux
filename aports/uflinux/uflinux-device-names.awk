# Generate eudev match records from PCI or USB vendor and product IDs.
BEGIN {
    if (bus != "pci" && bus != "usb")
        exit 1
    print "# Generated from hwdata's " bus ".ids"
}

/^#/ {
    if (!started)
        print
    next
}

/^[[:xdigit:]][[:xdigit:]][[:xdigit:]][[:xdigit:]][[:space:]]/ {
    started = 1
    vendor = toupper($1)
    name = $0
    sub(/^[[:xdigit:]]+[[:space:]]+/, "", name)
    if (bus == "pci")
        printf "\npci:v0000%s*\n", vendor
    else
        printf "\nusb:v%s*\n", vendor
    printf " ID_VENDOR_FROM_DATABASE=%s\n", name
    next
}

/^\t[[:xdigit:]][[:xdigit:]][[:xdigit:]][[:xdigit:]][[:space:]]/ && vendor != "" {
    product = toupper($1)
    name = $0
    sub(/^\t[[:xdigit:]]+[[:space:]]+/, "", name)
    if (bus == "pci")
        printf "\npci:v0000%sd0000%s*\n", vendor, product
    else
        printf "\nusb:v%sp%s*\n", vendor, product
    printf " ID_MODEL_FROM_DATABASE=%s\n", name
    next
}

/^[^[:space:]]/ { vendor = "" }

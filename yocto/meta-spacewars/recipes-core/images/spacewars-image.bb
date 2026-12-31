SUMMARY = "Space-Wars kiosk image for Raspberry Pi"
DESCRIPTION = "A minimal Raspberry Pi image that boots directly into the Space-Wars Slint client."
LICENSE = "MIT"

inherit pi-base-image
inherit extrausers
require spacewars-boot-identity.inc
require spacewars-image-identity.inc

# The upstream pi-base image class asks for networkmanager-nmtui, but the
# NetworkManager recipe in this layer set does not emit that split package.
IMAGE_INSTALL:remove = "networkmanager-nmtui"

# wic names the image's disk after this. Keep it aligned with kas-spacewars.yml.
BOOT_DEVICE = "sda"

# Keep the flashed root's stock fstab. wic would add /dev/${BOOT_DEVICE}N
# entries for /boot and /data; a card has no /dev/sda4, so its boot would wait
# for that device and stop in emergency mode. boot.mount and data.mount mount
# both partitions by label from either medium, as installed updates already do.
WIC_CREATE_EXTRA_ARGS:append = " --no-fstab-update"

HOSTNAME_DEFAULT = "spacewars"

# Runtime user for the kiosk process.
EXTRA_USERS_PARAMS = " \
    groupadd -g 1000 spacewars; \
    useradd -m -u 1000 -s /bin/bash -g spacewars -G input,video,audio spacewars; \
    usermod -p '*' spacewars; \
    groupadd -g 1001 swadmin; \
    useradd -m -u 1001 -s /bin/bash -g swadmin swadmin; \
    usermod -p '*' swadmin; \
"

setup_spacewars_home() {
    install -d -m 700 ${IMAGE_ROOTFS}/home/spacewars/.ssh
    touch ${IMAGE_ROOTFS}/home/spacewars/.ssh/authorized_keys
    chmod 600 ${IMAGE_ROOTFS}/home/spacewars/.ssh/authorized_keys
    chown -R spacewars:spacewars ${IMAGE_ROOTFS}/home/spacewars
    install -d -m 700 ${IMAGE_ROOTFS}/home/swadmin/.ssh
    touch ${IMAGE_ROOTFS}/home/swadmin/.ssh/authorized_keys
    chmod 600 ${IMAGE_ROOTFS}/home/swadmin/.ssh/authorized_keys
    chown -R swadmin:swadmin ${IMAGE_ROOTFS}/home/swadmin
}
ROOTFS_POSTPROCESS_COMMAND:append = " setup_spacewars_home;"

setup_spacewars_ota_sudoers() {
    install -d -m 0750 ${IMAGE_ROOTFS}/etc/sudoers.d
    cat > ${IMAGE_ROOTFS}/etc/sudoers.d/spacewars-ota << 'EOF'
# Runtime installation is authorized only through the verified device service.
# Unsigned development maintenance requires separately provisioned root access.
# Do not restore legacy installer or general reboot grants for the kiosk UID.
EOF
    chmod 0440 ${IMAGE_ROOTFS}/etc/sudoers.d/spacewars-ota
    # Owner access is provisioned by the flash utility, never inherited from
    # the kiosk's login keys. The image contains no password or shared key.
    cat > ${IMAGE_ROOTFS}/etc/sudoers.d/spacewars-admin << 'EOF'
swadmin ALL=(root) NOPASSWD: ALL
EOF
    chmod 0440 ${IMAGE_ROOTFS}/etc/sudoers.d/spacewars-admin
}
ROOTFS_POSTPROCESS_COMMAND:append = " setup_spacewars_ota_sudoers;"

disable_text_console_for_kiosk() {
    install -d ${IMAGE_ROOTFS}/etc/systemd/system
    ln -sf /dev/null ${IMAGE_ROOTFS}/etc/systemd/system/getty@tty1.service
}
ROOTFS_POSTPROCESS_COMMAND:append = " disable_text_console_for_kiosk;"

# Standalone listeners prevent safe network-idle detection. NetworkManager can
# use dnsmasq as a private helper; rpcbind is a dependency of packagegroup-base-nfs
# from the nfs distro feature, not a NetworkManager helper. Keep those packages
# while masking unused standalone services and RPC socket activation at boot.
disable_unused_network_servers() {
    install -d ${IMAGE_ROOTFS}/etc/systemd/system
    for unit in dnsmasq.service rpcbind.service rpcbind.socket; do
        ln -sf /dev/null ${IMAGE_ROOTFS}/etc/systemd/system/$unit
    done
}
ROOTFS_POSTPROCESS_COMMAND:append = " disable_unused_network_servers;"

setup_boot_mount() {
    install -d ${IMAGE_ROOTFS}/boot
    install -d ${IMAGE_ROOTFS}/etc/systemd/system/local-fs.target.wants

    cat > ${IMAGE_ROOTFS}/etc/systemd/system/boot.mount << 'EOF'
[Unit]
Description=Boot partition
DefaultDependencies=no
# Check the same FAT volume before mounting it. After a power cut, a clean
# unmount alone cannot clear the dirty bit that was already set at mount.
Requires=systemd-fsck@dev-disk-by\x2dlabel-boot.service
After=local-fs-pre.target systemd-fsck@dev-disk-by\x2dlabel-boot.service
Before=local-fs.target

[Mount]
What=/dev/disk/by-label/boot
Where=/boot
Type=vfat
Options=defaults

[Install]
WantedBy=local-fs.target
EOF

    ln -sf ../boot.mount ${IMAGE_ROOTFS}/etc/systemd/system/local-fs.target.wants/boot.mount
}
ROOTFS_POSTPROCESS_COMMAND:append = " setup_boot_mount;"

setup_spacewars_coredumps() {
    install -d ${IMAGE_ROOTFS}/etc/systemd
    cat > ${IMAGE_ROOTFS}/etc/systemd/coredump.conf << 'EOF'
[Coredump]
Storage=external
Compress=yes
MaxUse=128M
KeepFree=256M
EOF

    rm -rf ${IMAGE_ROOTFS}/var/lib/systemd/coredump
    ln -s /data/spacewars/coredumps ${IMAGE_ROOTFS}/var/lib/systemd/coredump
}
ROOTFS_POSTPROCESS_COMMAND:append = " setup_spacewars_coredumps;"

setup_spacewars_timezone() {
    # Point /etc/localtime at the world-readable runtime symlink maintained by
    # engine-os-manager from /data/spacewars-system/timezone. Remove the static
    # /etc/timezone text file so tools do not disagree with /etc/localtime.
    rm -f ${IMAGE_ROOTFS}/etc/localtime ${IMAGE_ROOTFS}/etc/timezone
    ln -s /run/spacewars-timezone/localtime ${IMAGE_ROOTFS}/etc/localtime
}
ROOTFS_POSTPROCESS_COMMAND:append = " setup_spacewars_timezone;"

IMAGE_INSTALL:append = " \
    alsa-utils \
    dosfstools \
    file \
    jq \
    nmon \
    rsync \
    screen \
    strace \
    tzdata-africa \
    tzdata-americas \
    tzdata-asia \
    tzdata-atlantic \
    tzdata-australia \
    tzdata-core \
    tzdata-europe \
    tzdata-pacific \
    tree \
    vim \
"

IMAGE_INSTALL:append = " \
    linux-firmware-rpidistro-bcm43455 \
    linux-firmware-rpidistro-bcm43456 \
"

IMAGE_INSTALL:append = " \
    spacewars \
    spacewars-hardware \
    spacewars-bluetooth \
    spacewars-ssh-host-keys \
    spacewars-journal \
"

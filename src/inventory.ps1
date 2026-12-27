[Console]::OutputEncoding = [Text.UTF8Encoding]::new()
$ErrorActionPreference = 'SilentlyContinue'
function Field($section, $name, $value) {
    if ("$value".Trim()) { "$section|$name|$value" -replace '[\r\n]+',' ' }
}
$processors = @(Get-CimInstance Win32_Processor)
if ($processors.Count) {
    Field 5 'Sockets' $processors.Count
    Field 5 'Physical cores' ($processors | Measure-Object NumberOfCores -Sum).Sum
    Field 5 'Logical processors' ($processors | Measure-Object NumberOfLogicalProcessors -Sum).Sum
}
foreach ($p in $processors) {
    Field 5 'Processor' $p.Name
    Field 5 'Socket' $p.SocketDesignation
    Field 5 'Base / rated frequency' "$($p.MaxClockSpeed) MHz"
    Field 5 'Virtualization in firmware' $p.VirtualizationFirmwareEnabled
}
$caches = Get-CimInstance Win32_CacheMemory
foreach ($level in 1..3) {
    $size = ($caches | Where-Object Level -eq ($level + 2) | Measure-Object InstalledSize -Sum).Sum
    if (!$size -and $level -gt 1) {
        $size = ($processors | Measure-Object "L${level}CacheSize" -Sum).Sum
    }
    if ($size -gt 0) { Field 5 "L$level cache" ("{0:n0} KiB" -f $size) }
}
Field 5 'Hypervisor present' (Get-CimInstance Win32_ComputerSystem).HypervisorPresent
foreach ($b in Get-CimInstance Win32_BaseBoard) {
    Field 5 'Mainboard' "$($b.Manufacturer)  $($b.Product)"
}
foreach ($b in Get-CimInstance Win32_BIOS) {
    Field 5 'BIOS' $b.SMBIOSBIOSVersion
}
$modules = @(Get-CimInstance Win32_PhysicalMemory)
$arrays = @(Get-CimInstance Win32_PhysicalMemoryArray)
$slots = ($arrays | Measure-Object MemoryDevices -Sum).Sum
if ($slots) { Field 6 'Slots used' "$($modules.Count) of $slots" }
$maximum = ($arrays | Measure-Object MaxCapacityEx -Sum).Sum
if ($maximum -gt 0) { Field 6 'Firmware capacity limit' ("{0:n0} GiB" -f ($maximum / 1MB)) }
foreach ($m in $modules) {
    $type = @{24='DDR3';26='DDR4';30='LPDDR4';34='DDR5';35='LPDDR5'}[[int]$m.SMBIOSMemoryType]
    $form = @{8='DIMM';12='SO-DIMM';21='BGA';22='FPBGA';23='LGA'}[[int]$m.FormFactor]
    $speed = if ($m.ConfiguredClockSpeed) { "$($m.ConfiguredClockSpeed) MT/s" } elseif ($m.Speed) { "$($m.Speed) MT/s rated" } else { 'Speed unavailable' }
    $module = [ordered]@{
        slot = "$($m.DeviceLocator)".Trim()
        capacity = [long]$m.Capacity
        kind = "$type $form".Trim()
        speed = $speed
        manufacturer = "$($m.Manufacturer)".Trim()
        part = "$($m.PartNumber)".Trim()
    }
    Field 6 'module' ($module | ConvertTo-Json -Compress)
}
$pageFiles = @(Get-CimInstance Win32_PageFileUsage)
foreach ($page in $pageFiles) {
    $file = [ordered]@{
        name = [string]$page.Name
        used = [long]$page.CurrentUsage
        capacity = [long]$page.AllocatedBaseSize
        peak = [long]$page.PeakUsage
    }
    Field 6 'pagefile' ($file | ConvertTo-Json -Compress)
}
foreach ($g in Get-CimInstance Win32_VideoController) {
    $display = [ordered]@{
        name = [string]$g.Name
        driver = [string]$g.DriverVersion
        date = if ($g.DriverDate) { $g.DriverDate.ToUniversalTime().ToString('yyyy-MM-dd') } else { '' }
        mode = if ($g.CurrentHorizontalResolution) { "$($g.CurrentHorizontalResolution) x $($g.CurrentVerticalResolution)" } else { '' }
        refresh = if ($g.CurrentRefreshRate -gt 1) { "$($g.CurrentRefreshRate) Hz" } else { '' }
    }
    Field 7 'display' ($display | ConvertTo-Json -Compress)
}
foreach ($g in Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0*') {
    $bytes = $g.'HardwareInformation.qwMemorySize'
    if ($bytes -gt 0) { Field 7 $g.DriverDesc ('{0:n2} GiB reported by driver' -f ($bytes / 1GB)) }
}
$partitions = Get-Partition
$volumes = Get-Volume
$physical = Get-PhysicalDisk
$disks = @(Get-Disk)
foreach ($d in $disks) {
    $pd = $physical | Where-Object { $_.DeviceId -eq [string]$d.Number -and $_.Size -eq $d.Size } | Select-Object -First 1
    $sensors = @()
    if ($pd) {
        $r = $pd | Get-StorageReliabilityCounter
        if ($r.Temperature -gt 0 -and $r.Temperature -lt 150) { $sensors += "$($r.Temperature) C" }
        if ($null -ne $r.Wear -and $r.Wear -le 100) { $sensors += "$($r.Wear)% wear" }
        if ($r.PowerOnHours -gt 0) { $sensors += "$($r.PowerOnHours) powered hours" }
        if ($null -ne $r.ReadErrorsUncorrected) { $sensors += "$($r.ReadErrorsUncorrected) uncorrected read errors" }
        if ($null -ne $r.WriteErrorsUncorrected) { $sensors += "$($r.WriteErrorsUncorrected) uncorrected write errors" }
    }
    $roles = @()
    if ($d.IsBoot) { $roles += 'Windows' }
    if ($d.IsSystem) { $roles += 'System' }
    $layout = foreach ($p in $partitions | Where-Object DiskNumber -eq $d.Number | Sort-Object Offset) {
        $letter = if ([int]$p.DriveLetter -gt 0) { "$($p.DriveLetter):" } else { '' }
        if ($letter -and ($pageFiles | Where-Object Name -Like "$letter*")) { $roles += 'Page file' }
        $v = $volumes | Where-Object { ($letter -and $_.DriveLetter -eq $p.DriveLetter) -or ($_.Path -and $_.Path -in $p.AccessPaths) } | Select-Object -First 1
        [ordered]@{
            number = [int]$p.PartitionNumber
            kind = [string]$p.Type
            letter = $letter
            size = [long]$p.Size
            offset = [long]$p.Offset
            filesystem = [string]$v.FileSystem
            formatted = [long]$v.Size
            free = [long]$v.SizeRemaining
        }
    }
    $record = [ordered]@{
        number = [int]$d.Number
        model = [string]$d.FriendlyName
        size = [long]$d.Size
        bus = [string]$d.BusType
        media = if ($pd -and $pd.MediaType -ne 'Unspecified') { [string]$pd.MediaType } else { '' }
        health = [string]$d.HealthStatus
        state = $d.OperationalStatus -join ', '
        style = [string]$d.PartitionStyle
        roles = $roles -join ' + '
        layout = @($layout | Where-Object { $null -ne $_ })
        sectors = "$($d.LogicalSectorSize) / $($d.PhysicalSectorSize) B"
        reliability = $sensors -join '   /   '
        firmware = [string]$d.FirmwareVersion
    }
    Field 10 'device' ($record | ConvertTo-Json -Compress -Depth 4)
}
if (!$disks.Count -or !$partitions) {
    foreach ($d in Get-CimInstance Win32_DiskDrive) {
        if ($null -eq $d.Index -or $d.Index -in $disks.Number) { continue }
        $record = [ordered]@{
            number = [int]$d.Index
            model = [string]$d.Model
            size = [long]$d.Size
            firmware = [string]$d.FirmwareRevision
            state = [string]$d.Status
            media = ''; bus = ''; health = ''; style = ''; roles = ''
            layout = @(); sectors = ''; reliability = ''
        }
        Field 10 'device' ($record | ConvertTo-Json -Compress)
    }
}
foreach ($a in Get-NetAdapter) {
    $adapter = [ordered]@{
        name = [string]$a.Name
        description = [string]$a.InterfaceDescription
        status = [string]$a.Status
        link = [string]$a.LinkSpeed
    }
    Field 9 'adapter' ($adapter | ConvertTo-Json -Compress)
}
foreach ($b in Get-CimInstance Win32_Battery) {
    Field 4 'Battery' $b.Name
    Field 4 'Chemistry code' $b.Chemistry
}
foreach ($b in Get-CimInstance -Namespace root\wmi BatteryStaticData) {
    if ($b.DesignedCapacity) { Field 4 'Design capacity' "$($b.DesignedCapacity) mWh" }
}
foreach ($b in Get-CimInstance -Namespace root\wmi BatteryFullChargedCapacity) {
    if ($b.FullChargedCapacity) { Field 4 'Full charge capacity' "$($b.FullChargedCapacity) mWh" }
}

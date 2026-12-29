/* Exercise NVK's budget counters without executing the game or submitting work. */
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <stdlib.h>
#include <strings.h>

#define CHECK(expr) do { VkResult r = (expr); if (r != VK_SUCCESS) { \
    fprintf(stderr, "%s returned %d\n", #expr, r); return 1; } } while (0)

static VkDeviceSize usage(VkPhysicalDevice card, unsigned heap, const char *phase) {
    VkPhysicalDeviceMemoryBudgetPropertiesEXT counters = {
        .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MEMORY_BUDGET_PROPERTIES_EXT
    };
    VkPhysicalDeviceMemoryProperties2 memory = {
        .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MEMORY_PROPERTIES_2, .pNext = &counters
    };
    vkGetPhysicalDeviceMemoryProperties2(card, &memory);
    printf("%s  usage %llu MiB  budget %llu MiB\n", phase,
           (unsigned long long)counters.heapUsage[heap] >> 20,
           (unsigned long long)counters.heapBudget[heap] >> 20);
    if (!counters.heapBudget[heap]) exit(1);
    return counters.heapUsage[heap];
}

int main(void) {
    VkApplicationInfo app = {
        .sType = VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_3
    };
    VkInstanceCreateInfo info = {
        .sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &app
    };
    VkInstance instance;
    CHECK(vkCreateInstance(&info, NULL, &instance));
    VkPhysicalDevice cards[16], card = VK_NULL_HANDLE;
    uint32_t count = 16;
    CHECK(vkEnumeratePhysicalDevices(instance, &count, cards));
    const char *pick = getenv("VI_GPU");
    for (unsigned i = 0; i < count; ++i) {
        VkPhysicalDeviceProperties props;
        vkGetPhysicalDeviceProperties(cards[i], &props);
        char id[32];
        snprintf(id, sizeof id, "%04x:%04x", props.vendorID, props.deviceID);
        if (props.vendorID == 0x10de && (!pick || !strcasecmp(pick, id))) {
            card = cards[i];
            puts(props.deviceName);
            break;
        }
    }
    if (!card) return 1;
    VkPhysicalDeviceMemoryProperties props;
    vkGetPhysicalDeviceMemoryProperties(card, &props);
    unsigned type = 0;
    for (; type < props.memoryTypeCount; ++type) {
        unsigned flags = props.memoryTypes[type].propertyFlags;
        if ((flags & VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT) &&
            !(flags & (VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT | VK_MEMORY_PROPERTY_PROTECTED_BIT)))
            break;
    }
    if (type == props.memoryTypeCount) return 1;
    unsigned heap = props.memoryTypes[type].heapIndex;
    const float priority = 1.f;
    VkDeviceQueueCreateInfo queue = {
        .sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueFamilyIndex = 0,
        .queueCount = 1, .pQueuePriorities = &priority
    };
    const char *extension = VK_EXT_MEMORY_BUDGET_EXTENSION_NAME;
    VkDeviceCreateInfo device_info = {
        .sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
        .queueCreateInfoCount = 1, .pQueueCreateInfos = &queue,
        .enabledExtensionCount = 1, .ppEnabledExtensionNames = &extension
    };
    VkDevice device;
    CHECK(vkCreateDevice(card, &device_info, NULL, &device));
    VkMemoryAllocateInfo alloc = {
        .sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
        .allocationSize = 128u << 20, .memoryTypeIndex = type
    };
    VkDeviceMemory block;
    VkDeviceSize before = usage(card, heap, "Before");
    CHECK(vkAllocateMemory(device, &alloc, NULL, &block));
    VkDeviceSize during = usage(card, heap, "Allocated");
    vkFreeMemory(device, block, NULL);
    VkDeviceSize after = usage(card, heap, "Released");
    vkDestroyDevice(device, NULL);
    vkDestroyInstance(instance, NULL);
    if (during <= before || after >= during) {
        fputs("The device-local usage counter did not follow the allocation.\n", stderr);
        return 1;
    }
    return 0;
}

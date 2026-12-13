/* A short-lived probe keeps Vulkan loader and ICD state out of the GLES
 * fallback. Pila checks the actual GBM context on the selected seat GPU. */
#include <vulkan/vulkan.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>

static bool usable(VkPhysicalDevice device)
{
    VkPhysicalDeviceProperties props;
    vkGetPhysicalDeviceProperties(device, &props);
    switch (props.deviceType) {
    case VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU:
    case VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU:
    case VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU:
        break;
    default:
        return false;
    }

    uint32_t n = 0;
    vkGetPhysicalDeviceQueueFamilyProperties(device, &n, NULL);
    VkQueueFamilyProperties *queues = calloc(n, sizeof(*queues));
    if (!queues)
        return false;
    vkGetPhysicalDeviceQueueFamilyProperties(device, &n, queues);
    bool graphics = false;
    for (uint32_t i = 0; i < n; i++)
        graphics |= (queues[i].queueFlags & VK_QUEUE_GRAPHICS_BIT) != 0;
    free(queues);
    if (!graphics || vkEnumerateDeviceExtensionProperties(device, NULL, &n, NULL) != VK_SUCCESS)
        return false;

    VkExtensionProperties *extensions = calloc(n, sizeof(*extensions));
    if (!extensions)
        return false;
    bool dma_buf = false, modifiers = false;
    if (vkEnumerateDeviceExtensionProperties(device, NULL, &n, extensions) == VK_SUCCESS) {
        for (uint32_t i = 0; i < n; i++) {
            const char *name = extensions[i].extensionName;
            dma_buf |= !strcmp(name, VK_EXT_EXTERNAL_MEMORY_DMA_BUF_EXTENSION_NAME);
            modifiers |= !strcmp(name, VK_EXT_IMAGE_DRM_FORMAT_MODIFIER_EXTENSION_NAME);
        }
    }
    free(extensions);
    return dma_buf && modifiers;
}

int main(void)
{
    VkInstanceCreateInfo info = { .sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO };
    VkInstance instance;
    if (vkCreateInstance(&info, NULL, &instance) != VK_SUCCESS)
        return EXIT_FAILURE;
    int result = EXIT_FAILURE;
    uint32_t n = 0;
    if (vkEnumeratePhysicalDevices(instance, &n, NULL) == VK_SUCCESS && n) {
        VkPhysicalDevice *devices = calloc(n, sizeof(*devices));
        if (devices && vkEnumeratePhysicalDevices(instance, &n, devices) == VK_SUCCESS) {
            for (uint32_t i = 0; i < n; i++) {
                if (usable(devices[i])) {
                    result = EXIT_SUCCESS;
                    break;
                }
            }
        }
        free(devices);
    }
    vkDestroyInstance(instance, NULL);
    return result;
}

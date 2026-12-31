# Builds the images of all products at once: docker buildx bake
variable "REGISTRY" {
  default = "ghcr.io/polder-suite"
}

# Separated by commas.
variable "TAGS" {
  default = "dev"
}

# Named here, because `compose.yaml` is read too and has nothing to build.
group "default" {
  targets = ["product"]
}

target "product" {
  name = product
  matrix = {
    product = ["on-call", "catalog", "work", "docs", "hub"]
  }
  args = {
    PRODUCT = product
  }
  tags = [for tag in split(",", TAGS) : "${REGISTRY}/polder-${product}:${tag}"]
  labels = {
    "org.opencontainers.image.source"   = "https://github.com/Polder-Suite/polder"
    "org.opencontainers.image.licenses" = "AGPL-3.0-only"
  }
}

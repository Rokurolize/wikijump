<script lang="ts">
  import { fromAction } from "svelte/attachments"
  import {
    formatFileSize,
    MAX_MULTI_FILE_UPLOAD,
    mergeQueuedFiles,
    removeQueuedFile
  } from "$lib/file-upload-batch"
  import { errorPopupState } from "$lib/layout/stores.svelte"
  import { untrack } from "svelte"
  import { filesProxy, superForm } from "sveltekit-superforms"

  import type { PageProps } from "./$types"
  import type { FileAction } from "./file-pane-state"

  let {
    data,
    activeFileAction = $bindable(),
    wikidot,
    getFileList
  }: {
    data: PageProps["data"]
    activeFileAction: FileAction | null
    wikidot: boolean
    getFileList: (deleted?: boolean) => Promise<void>
  } = $props()

  const {
    form: uploadForm,
    enhance: uploadEnhance,
    reset: uploadReset
  } = superForm(
    untrack(() => data.forms.fileUploadForm),
    {
      dataType: "json",
      onSubmit: async ({ jsonData }) => {
        jsonData({
          ...$uploadForm,
          siteId: data.site.site_id,
          pageId: data.page?.page_id
        })
      },
      onResult: async ({ result }) => {
        if (result.type === "success" && result.data) {
          uploadReset()
          queuedFiles = []
          dropNotice = null
          activeFileAction = null
          await getFileList()
        }
        if (result.type === "failure" && result.data) {
          errorPopupState.current = {
            state: true,
            message: result.data.message,
            data: result.data.data
          }
        }
      }
    }
  )
  const uploadFiles = filesProxy(uploadForm, "files")
  let queuedFiles = $state<File[]>([])
  let isDragging = $state(false)
  let dropNotice = $state<string | null>(null)

  function syncFilesProxy(nextFiles: File[]) {
    queuedFiles = nextFiles
    const dt = new DataTransfer()
    for (const entry of nextFiles) {
      dt.items.add(entry)
    }
    uploadFiles.set(dt.files)
  }

  function addIncomingFiles(fileList: FileList | null) {
    if (!fileList || fileList.length === 0) return
    const merged = mergeQueuedFiles(queuedFiles, Array.from(fileList))
    syncFilesProxy(merged.files)
    if (merged.overflowCount > 0) {
      dropNotice = `Up to ${MAX_MULTI_FILE_UPLOAD} files can be uploaded at once.`
    } else if (merged.skippedDuplicates.length > 0) {
      dropNotice = `Skipped duplicate file(s): ${merged.skippedDuplicates.join(", ")}`
    } else {
      dropNotice = null
    }
  }

  function handleDrop(event: DragEvent) {
    event.preventDefault()
    isDragging = false
    addIncomingFiles(event.dataTransfer?.files ?? null)
  }
</script>

{#if activeFileAction === "upload"}
  <form
    id="file-upload"
    class="file-upload"
    action="?/fileUpload"
    enctype="multipart/form-data"
    method="POST"
    {@attach fromAction(uploadEnhance)}
  >
    <div class="file-form-field">
      <label for="file-upload-file-input">
        {data.internationalization?.["wiki-page-file-upload.select"]}
      </label>
      <div
        class={["file-dropzone", { dragging: isDragging }]}
        role="region"
        aria-label="File upload dropzone"
        ondragover={(event) => {
          event.preventDefault()
          isDragging = true
        }}
        ondragleave={() => {
          isDragging = false
        }}
        ondrop={handleDrop}
      >
        <input
          id="file-upload-file-input"
          name="files"
          class="file-attribute file"
          multiple
          onchange={(event) => {
            const input = event.currentTarget
            addIncomingFiles(input.files)
          }}
          type="file"
        />
        <p class="file-dropzone-hint">
          Drag and drop one or more files here, or choose up to {MAX_MULTI_FILE_UPLOAD} files.
        </p>
      </div>
      {#if dropNotice}
        <p class="file-dropzone-notice" role="status">{dropNotice}</p>
      {/if}
      {#if queuedFiles.length > 0}
        <ul class="file-upload-queue">
          {#each queuedFiles as entry, idx (entry.name)}
            <li class="file-upload-queue-item">
              <span class="file-upload-queue-name">{entry.name}</span>
              <span class="file-upload-queue-size">{formatFileSize(entry.size)}</span>
              <button
                class="file-upload-queue-remove"
                onclick={() => syncFilesProxy(removeQueuedFile(queuedFiles, idx))}
                type="button"
              >
                ×
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
    {#if queuedFiles.length <= 1}
      <div class="file-form-field">
        <label for="file-upload-name-input">
          {data.internationalization?.["wiki-page-file-upload.name"]}
        </label>
        <input
          id="file-upload-name-input"
          name="name"
          class="file-attribute file-name"
          placeholder={queuedFiles[0]?.name}
          type="text"
          bind:value={$uploadForm.name}
        />
      </div>
    {/if}
    <textarea
      name="comments"
      class="file-form-field file-comments"
      placeholder={data.internationalization?.["wiki-page-revision-comments"]}
      bind:value={$uploadForm.comments}></textarea>
    {#if wikidot}
      <div class="buttons">
        <input
          class="btn btn-default"
          onclick={() => {
            uploadReset()
            queuedFiles = []
            dropNotice = null
            activeFileAction = null
          }}
          type="button"
          value={data.internationalization?.cancel}
        />
        <input
          class="btn btn-primary"
          type="submit"
          value={data.internationalization?.upload}
        />
      </div>
    {:else}
      <div class="action-row file-upload-actions">
        <button
          class="action-button file-upload-button button-cancel clickable"
          onclick={() => {
            uploadReset()
            queuedFiles = []
            dropNotice = null
            activeFileAction = null
          }}
          type="button"
        >
          {data.internationalization?.cancel}
        </button>
        <button
          class="action-button file-upload-button button-upload clickable"
          type="submit"
        >
          {data.internationalization?.upload}
        </button>
      </div>
    {/if}
  </form>
{/if}

<style lang="scss">
  .file-upload {
    display: flex;
    flex-direction: column;
    gap: 15px;
    align-items: stretch;
    justify-content: stretch;
    width: 100%;
  }

  .file-upload .file-attribute {
    max-width: 100%;
  }

  .file-dropzone {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px;
    border: 2px dashed var(--border-color, #999);
    border-radius: 6px;
  }

  .file-dropzone.dragging {
    background-color: rgba(43, 108, 176, 0.08);
    border-color: var(--accent-color, #2b6cb0);
  }

  .file-dropzone-hint {
    margin: 0;
    font-size: 0.9em;
    opacity: 0.85;
  }

  .file-dropzone-notice {
    margin: 4px 0 0;
    font-size: 0.9em;
  }

  .file-upload-queue {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 0;
    margin: 8px 0 0;
    list-style: none;
  }

  .file-upload-queue-item {
    display: flex;
    gap: 8px;
    align-items: center;
  }

  .file-upload-queue-name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .file-upload-queue-size {
    font-size: 0.85em;
    opacity: 0.75;
  }
</style>
